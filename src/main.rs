mod api;
mod download;
mod storage;
mod scan;
mod replies;

use anyhow::{anyhow,bail,Context,Result};
use api::{Api,ApiTemplates,Kind,Media,Page,Profile,PostRequest};
use chrono::Local;
use crossbeam_channel::{bounded,unbounded,Sender};
use download::{Job,Metrics,Window};
use reqwest::{blocking::Client,redirect::Policy,Proxy};
use serde::{Deserialize,Serialize};
use std::{collections::{HashMap,HashSet,VecDeque},env,fs,io::{self,Write},path::{Path,PathBuf},sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant}};
use storage::{Index,SkipReason,account_folder};

#[derive(Deserialize,Clone)]
#[serde(default)]
struct Config{
    cookie:String,save_dir:String,accounts:String,account_workers:usize,download_workers:usize,
    mode:String,max_pages:usize,no_progress_pages:usize,page_delay_ms:u64,show_skip_log:bool,download_attempts:usize,max_file_mb:u64,proxy:String,
    include_replies:bool,
}
impl Default for Config{
    fn default()->Self{Self{cookie:String::new(),save_dir:"./downloads".into(),accounts:String::new(),
        account_workers:2,download_workers:6,mode:"incremental".into(),max_pages:500,no_progress_pages:3,page_delay_ms:850,
        download_attempts:3,max_file_mb:2048,proxy:String::new(),show_skip_log:true,include_replies:true}}
}
#[derive(Clone,Debug)]
struct Account{label:Option<String>,handle:String}
fn parse_accounts(text:&str)->Result<Vec<Account>>{
    let mut out=Vec::new();let mut seen=HashSet::new();
    for raw in text.split(|c|matches!(c,','|'，'|'\n'|'\r')){
        let s=raw.trim();if s.is_empty()||s.starts_with('#'){continue}
        let (label,handle)=match s.rsplit_once('@'){
            Some((l,h))=>(if l.trim().is_empty(){None}else{Some(l.trim().to_string())},h.trim()),
            None=>(None,s),
        };
        if handle.is_empty()||handle.len()>15||!handle.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')||
            matches!(handle.to_ascii_lowercase().as_str(),"home"|"search"|"explore"|"settings"|"login"|"i"|"messages"|"notifications"){
            bail!("无效 Handle：{handle}")
        }
        if let Some(l)=&label {if storage::safe_name(l).is_empty(){bail!("无效文件夹名前缀：{l}")}}
        if seen.insert(handle.to_ascii_lowercase()){out.push(Account{label,handle:handle.to_string()});}
    }
    if out.is_empty(){bail!("未输入账号")}
    if out.len()>100{bail!("单批最多100个账号，请分批")}
    Ok(out)
}
fn parse_inputs(text:&str)->Result<(Vec<Account>,Vec<PostRequest>)>{
    let mut account_parts=Vec::new();
    let mut posts=Vec::new();
    let mut seen=HashSet::new();
    for raw in text.split(|c|matches!(c,','|'，'|'\n'|'\r')){
        let raw=raw.trim();
        if raw.is_empty()||raw.starts_with('#'){continue}
        if raw.contains("://")||["x.com/","twitter.com/","www.x.com/","www.twitter.com/","mobile.twitter.com/"].iter().any(|p|raw.starts_with(*p)){
            let post=PostRequest::parse(raw)?;
            if seen.insert(post.id.clone()){posts.push(post);}
        }else{account_parts.push(raw);}
    }
    let accounts=if account_parts.is_empty(){Vec::new()}else{parse_accounts(&account_parts.join(","))?};
    if accounts.is_empty()&&posts.is_empty(){bail!("请输入账号或推文链接")}
    if accounts.len()+posts.len()>100{bail!("单批最多100个不同账号或推文，请分批")}
    Ok((accounts,posts))
}
fn load_config()->Result<Config>{
    let mut c:Config=serde_json::from_str(fs::read_to_string("settings.json").context("请在程序目录准备 settings.json")?.trim_start_matches('\u{feff}')).context("settings.json 格式错误")?;
    if let Ok(v)=env::var("X_MEDIA_COOKIE"){if !v.trim().is_empty(){c.cookie=v;}}
    if c.max_pages==0 {c.max_pages=500;} // V0.1 compatibility: never unbounded.
    if !(1..=10000).contains(&c.max_pages)||!(1..=20).contains(&c.no_progress_pages){bail!("max_pages 范围 1~10000，no_progress_pages 范围 1~20")}
    if c.save_dir.trim().is_empty(){bail!("save_dir 不能为空")}
    if !(1..=8).contains(&c.account_workers)||!(1..=16).contains(&c.download_workers)||
       !(1..=5).contains(&c.download_attempts)||!(1..=16384).contains(&c.max_file_mb)||!(250..=30000).contains(&c.page_delay_ms){
        bail!("配置范围：账号并发1~8，下载并发1~16，尝试次数1~5，单文件1~16384MB，分页等待250~30000ms")
    }
    if !matches!(c.mode.as_str(),"incremental"|"full"|"fast"){bail!("mode 必须为 incremental、full 或 fast")}
    Ok(c)
}
fn make_client(cfg:&Config,api:bool)->Result<Client>{
    let mut b=Client::builder().redirect(Policy::none()).connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(if api{60}else{900})).user_agent("XMediaLocal/0.6");
    if !cfg.proxy.trim().is_empty(){b=b.proxy(Proxy::all(&cfg.proxy).map_err(|_|anyhow!("代理配置格式错误"))?);}
    b.build().map_err(|_|anyhow!("无法初始化 HTTP 客户端"))
}
#[derive(Clone,Debug)]
struct SkipDetail {
    phase:String,
    media_key:String,
    kind:String,
    reason:SkipReason,
    retained_filename:String,
}
#[derive(Default,Clone,Serialize,Debug)]
struct Report {
    handle:String,label:String,folder:String,pages:usize,
    task_mode:String,requested_post_ids:String,detail_requests:usize,detail_unresolved:usize,
    profile_total_posts:Option<u64>,scanned_posts:usize,media_posts:usize,
    found:usize,found_images:usize,found_videos:usize,
    queued_images:usize,queued_videos:usize,planned_media_refs:usize,
    saved_images:usize,saved_videos:usize,skipped:usize,failed:usize,unavailable:usize,unattempted:usize,
    skip_post_index:usize,skip_asset_index:usize,skip_filename_match:usize,
    skip_sha256_match:usize,skip_batch_alias:usize,
    skip_scan:usize,skip_download:usize,
    #[serde(skip_serializing)]
    skip_details:Vec<SkipDetail>,
    #[serde(skip_serializing)]
    show_skip_log:bool,
    parse_errors:usize,scan_end_confirmed:bool,scan_seconds:f64,download_seconds:f64,
    stop_reason:String,download_status:String,
    media_scan_end_confirmed:bool,
    replies_requested:bool,replies_pages:usize,replies_scanned_posts:usize,replies_media_posts:usize,
    replies_images:usize,replies_videos:usize,replies_added_images:usize,replies_added_videos:usize,
    replies_scan_end_confirmed:bool,replies_status:String,
}
impl Report {
    fn new(a:&Account)->Self {
        Self{handle:format!("@{}",a.handle),label:a.label.clone().unwrap_or_default(),show_skip_log:true,..Default::default()}
    }
    fn record_skip(&mut self,m:&Media,phase:&str,reason:SkipReason,retained:&str){
        self.skipped+=1;
        match reason {
            SkipReason::PostIndex=>self.skip_post_index+=1,
            SkipReason::AssetIndex=>self.skip_asset_index+=1,
            SkipReason::Filename=>self.skip_filename_match+=1,
            SkipReason::Sha256=>self.skip_sha256_match+=1,
            SkipReason::BatchAlias=>self.skip_batch_alias+=1,
        }
        if phase=="扫描"{self.skip_scan+=1;}else{self.skip_download+=1;}
        let key=m.key();
        let kind=if m.kind==Kind::Image{"图片"}else{"视频"};
        if self.show_skip_log{println!("[跳过][{}] {} | {} | {} | {} | 保留 {}",phase,self.handle,kind,key,reason.label(),retained);}
        self.skip_details.push(SkipDetail{phase:phase.into(),media_key:key,kind:kind.into(),reason,retained_filename:retained.into()});
    }
    fn reason_count(&self,reason:SkipReason)->usize{
        match reason {
            SkipReason::PostIndex=>self.skip_post_index,
            SkipReason::AssetIndex=>self.skip_asset_index,
            SkipReason::Filename=>self.skip_filename_match,
            SkipReason::Sha256=>self.skip_sha256_match,
            SkipReason::BatchAlias=>self.skip_batch_alias,
        }
    }
    fn skip_summary(&self)->String{
        SkipReason::ALL.iter().map(|&reason|format!("{} {}",reason.label(),self.reason_count(reason))).collect::<Vec<_>>().join(" | ")
    }

}
struct Plan {
    report:Report,
    folder:Option<PathBuf>,
    groups:Vec<Vec<Media>>,
}
// All requests for one real author share one account plan, avoiding concurrent
// writes to the same account folder or duplicate jobs in mixed mode.
struct Work {
    account:Account,
    full:bool,
    profile:Option<Profile>,
    posts:Vec<(String,Page)>,
    detail_seconds:f64,
}
fn failed_post_plan(target:&PostRequest,why:String,attempted:bool,seconds:f64)->Plan{
    let account=Account{label:None,handle:target.handle.clone().unwrap_or_else(||"未知作者".into())};
    let mut report=Report::new(&account);
    report.task_mode="post".into();report.requested_post_ids=target.id.clone();
    report.detail_requests=if attempted{1}else{0};report.detail_unresolved=1;
    report.scan_seconds=seconds;report.stop_reason=why;
    println!("[推文读取失败] {} | {}",target.id,report.stop_reason);
    Plan{report,folder:None,groups:Vec::new()}
}
fn prepare_work(accounts:Vec<Account>,posts:Vec<PostRequest>,cfg:&Config,api:&Api,cancel:&AtomicBool,halt:&AtomicBool)->(Vec<Work>,Vec<Plan>){
    let mut work=Vec::new();
    let mut authors=HashMap::new();
    let mut failures=Vec::new();
    let has_full=!accounts.is_empty();
    let post_count=posts.len();
    for account in accounts{
        authors.insert(account.handle.to_ascii_lowercase(),work.len());
        work.push(Work{account,full:true,profile:None,posts:Vec::new(),detail_seconds:0.0});
    }
    for (post_number,target) in posts.into_iter().enumerate(){
        if cancel.load(Ordering::Relaxed)||halt.load(Ordering::Relaxed){
            failures.push(failed_post_plan(&target,"任务已停止；未读取指定推文".into(),false,0.0));continue
        }
        let started=Instant::now();
        println!("[指定推文] 正在直接读取推文 {}",target.id);
        match api.post(&target){
            Ok((profile,page))=>{
                let key=profile.handle.to_ascii_lowercase();
                let pos=if let Some(&i)=authors.get(&key){i}else{
                    let i=work.len();
                    let account=Account{label:None,handle:profile.handle.clone()};
                    work.push(Work{account,full:false,profile:None,posts:Vec::new(),detail_seconds:0.0});
                    authors.insert(key,i);i
                };
                if work[pos].profile.as_ref().map(|p|p.id!=profile.id).unwrap_or(false){
                    failures.push(failed_post_plan(&target,"同一 Handle 返回不同作者ID，停止以防归档错误".into(),true,started.elapsed().as_secs_f64()));
                }else{
                    if target.handle.as_ref().map(|h|!h.eq_ignore_ascii_case(&profile.handle)).unwrap_or(false){
                        println!("[指定推文] 链接中的旧 Handle 与实际作者不同；按服务端确认的 @{} 归档",profile.handle);
                    }
                    println!("[指定推文] {} | 作者 @{} | 发现 {} 个媒体引用",target.id,profile.handle,page.items.len());
                    work[pos].profile=Some(profile);
                    work[pos].posts.push((target.id.clone(),page));
                    work[pos].detail_seconds+=started.elapsed().as_secs_f64();
                }
            }
            Err(e)=>failures.push(failed_post_plan(&target,e.to_string(),true,started.elapsed().as_secs_f64())),
        }
        if (post_number+1<post_count||has_full)&&!cancel.load(Ordering::Relaxed)&&!halt.load(Ordering::Relaxed){thread::sleep(Duration::from_millis(cfg.page_delay_ms));}
    }
    (work,failures)
}
fn finalize_download(index:&mut Index,m:&Media,data:download::Downloaded)->Result<(Option<SkipReason>,String)> {
    if let Some((local,why))=index.lookup_with_reason(m)?{index.remember(m,&local)?;return Ok((Some(why),local.name))}
    if let Some(local)=index.same_content(data.size,&data.digest)?{
        index.remember(m,&local)?;
        return Ok((Some(SkipReason::Sha256),local.name));
    }
    let folder_name=index.folder.file_name().and_then(|x|x.to_str()).context("账号文件夹名称读取失败")?;
    let stem=format!("{}_{}_{}",folder_name,m.date,m.key());
    let local=download::place(data,&index.folder,&stem)?;
    index.remember_downloaded(m,&local)?;
    Ok((None,local.name))
}
fn scan_work(work:Work,root:&Path,cfg:&Config,api:&Api,reply_api:Option<&replies::RepliesApi>,cancel:&AtomicBool,halt:&AtomicBool)->Plan {
    use scan::{End,Inventory,Pagination};
    let start=Instant::now();
    let Work{account:a,full,profile:resolved_profile,posts,detail_seconds}=work;
    let mut plan=Plan{report:Report::new(&a),folder:None,groups:Vec::new()};
    plan.report.show_skip_log=cfg.show_skip_log;
    plan.report.task_mode=(if full{if posts.is_empty(){"account"}else{"mixed"}}else{"post"}).into();
    plan.report.requested_post_ids=posts.iter().map(|(id,_)|id.as_str()).collect::<Vec<_>>().join(";");
    plan.report.detail_requests=posts.len();
    plan.report.replies_requested=full&&cfg.include_replies;
    plan.report.replies_status=(if !full{"不适用于单条推文"}else if !cfg.include_replies{"已关闭"}else{"尚未扫描"}).into();
    let outcome=(||->Result<()> {
        let rep=&mut plan.report;
        if cancel.load(Ordering::Relaxed)||halt.load(Ordering::Relaxed){bail!("任务停止；此账号未扫描")}
        let profile=if full{
            let current=api.profile(&a.handle)?;
            if resolved_profile.as_ref().map(|p|p.id!=current.id).unwrap_or(false){bail!("账号与指定推文作者ID不一致")}
            current
        }else{resolved_profile.context("缺少指定推文作者信息")?};
        rep.profile_total_posts=profile.statuses_count;
        let label=a.label.as_deref().unwrap_or(&profile.name);
        rep.label=label.to_string();
        let folder=account_folder(root,label,&a.handle)?;
        rep.folder=folder.to_string_lossy().into_owned();
        plan.folder=Some(folder.clone());
        let mut index=Index::open(folder)?;
        if full{index.set_complete(false)?;}
        if full{println!("[扫描] {} | 主页推文总数: {} | {}",rep.handle,
            rep.profile_total_posts.map(|x|x.to_string()).unwrap_or_else(||"接口未提供".into()),rep.folder);}
        let mut cursor:Option<String>=None;
        let mut pagination=Pagination::new(cfg.max_pages,cfg.no_progress_pages);
        let mut inventory=Inventory::default();
        if full{loop {
            if cancel.load(Ordering::Relaxed){rep.stop_reason="用户停止扫描".into();break}
            if halt.load(Ordering::Relaxed){rep.stop_reason="X 访问受限；停止分页".into();break}
            let page=match api.page(&profile,cursor.as_deref()){
                Ok(p)=>p,Err(e)=>{rep.stop_reason=e.to_string();break}
            };
            let next=page.cursor.clone();
            let terminal=page.terminal;
            rep.parse_errors+=page.parse_errors;
            let (new_images,new_videos)=inventory.add(page);
            rep.scanned_posts=inventory.posts();
            rep.media_posts=inventory.media_posts();
            rep.found_images=inventory.images;
            rep.found_videos=inventory.videos;
            rep.found=rep.found_images+rep.found_videos;
            let decision=pagination.observe(new_images+new_videos,terminal,next.as_deref());
            rep.pages=pagination.pages;
            println!("[扫描] {} 第{}页 | 本页新增 图片 {} 视频 {} | 累计 图片 {} 视频 {} | 已扫描推文 {} / 含媒体推文 {} | 无新增连续页 {}/{}",
                rep.handle,rep.pages,new_images,new_videos,rep.found_images,rep.found_videos,rep.scanned_posts,rep.media_posts,pagination.stagnant,cfg.no_progress_pages);
            match decision {
                End::Terminal=>{rep.scan_end_confirmed=true;rep.stop_reason="接口返回末页或无下一页".into();break}
                End::RepeatedCursor=>{rep.stop_reason="接口返回重复游标；防循环停止，历史完整性未确认".into();break}
                End::NoProgress=>{rep.stop_reason=format!("连续 {} 页无新增媒体；防循环停止，历史完整性未确认",cfg.no_progress_pages);break}
                End::PageLimit=>{rep.stop_reason=format!("达到安全分页上限 {}；历史完整性未确认",cfg.max_pages);break}
                End::Continue=>{}
            }
            cursor=next;
            thread::sleep(Duration::from_millis(cfg.page_delay_ms));
        }}else{
            rep.scan_end_confirmed=true;
            rep.stop_reason="已读取指定推文详情；没有扫描账号其他历史内容".into();
        }
        rep.media_scan_end_confirmed=full&&rep.scan_end_confirmed;
        let mut reply_inventory=Inventory::default();
        if full&&cfg.include_replies {
            rep.replies_status=if let Some(reply_api)=reply_api {
                let mut pagination=replies::ReplyPagination::new(cfg.max_pages);
                let mut cursor:Option<String>=None;
                let mut errors=0usize;
                loop {
                    if cancel.load(Ordering::Relaxed)||halt.load(Ordering::Relaxed) {
                        break "补扫中断，未确认末页".into();
                    }
                    let page=match reply_api.page(&profile,cursor.as_deref()) {
                        Ok(p)=>p,Err(e)=>break e.to_string(),
                    };
                    let next=page.cursor.clone();let terminal=page.terminal;
                    errors+=page.parse_errors;rep.parse_errors+=page.parse_errors;
                    let (images,videos)=reply_inventory.add(page);
                    let decision=pagination.observe(terminal,next.as_deref());
                    rep.replies_pages=pagination.pages;
                    println!("[回复补扫] {} 第{}页 | 新图 {} 新视频 {} | 累计检查推文 {} | 含回复媒体推文 {}",
                        rep.handle,rep.replies_pages,images,videos,reply_inventory.posts(),reply_inventory.media_posts());
                    match decision {
                        End::Terminal=>{
                            rep.replies_scan_end_confirmed=errors==0;
                            break (if errors==0{"已达接口可见范围末页（不保证全部历史）"}else{"已达末页，但存在解析异常"}).into()
                        }
                        End::RepeatedCursor=>break "回复游标重复，末页未确认".into(),
                        End::PageLimit=>break "回复扫描达到安全页数上限，末页未确认".into(),
                        End::NoProgress=>break "回复扫描未确认末页".into(),
                        End::Continue=>{}
                    }
                    cursor=next;
                    thread::sleep(Duration::from_millis(cfg.page_delay_ms));
                }
            } else {"缺少授权 X_MEDIA_API_TOKEN；回复未补扫".into()};
            rep.replies_scanned_posts=reply_inventory.posts();
            rep.replies_media_posts=reply_inventory.media_posts();
            rep.replies_images=reply_inventory.images;rep.replies_videos=reply_inventory.videos;
            rep.scan_end_confirmed=rep.media_scan_end_confirmed&&rep.replies_scan_end_confirmed;
            rep.stop_reason=format!("{}；回复补扫：{}",rep.stop_reason,rep.replies_status);
        }
        // Direct detail media are preferred; account scan is independent of the
        // explicit links so they cannot prematurely trigger its stagnant-page guard.
        let mut combined=Inventory::default();
        for (_,page) in posts{rep.parse_errors+=page.parse_errors;combined.add(page);}
        combined.add(inventory.into_page());
        let (images,videos,conflicts)=combined.merge_replies(reply_inventory.into_page());
        if conflicts>0 {
            rep.parse_errors+=conflicts;
            rep.replies_scan_end_confirmed=false;
            rep.scan_end_confirmed=false;
            rep.replies_status=format!("{}；{} 个媒体位置冲突，需人工核查",rep.replies_status,conflicts);
            rep.stop_reason=format!("{}；存在回复媒体位置冲突",rep.stop_reason);
        }
        rep.replies_added_images=images;rep.replies_added_videos=videos;
        if rep.replies_requested {
            println!("[回复汇总] {} | 检查推文 {} | 回复媒体图 {} 视频 {} | 相对原清单新增图 {} 视频 {} | {}",
                rep.handle,rep.replies_scanned_posts,rep.replies_images,rep.replies_videos,images,videos,rep.replies_status);
        }
        let inventory=combined;
        rep.scanned_posts=inventory.posts();rep.media_posts=inventory.media_posts();
        rep.found_images=inventory.images;rep.found_videos=inventory.videos;
        rep.found=rep.found_images+rep.found_videos;
        // Phase 1 only prepares an inventory. No media HTTP download is dispatched here.
        // Keep the inventory order, group multiple references to the same asset into one request.
        let mut group_index:HashMap<String,usize>=HashMap::new();
        for m in inventory.items {
            match index.lookup_with_reason(&m) {
                Ok(Some((local,why)))=>{
                    match index.remember(&m,&local){
                        Ok(())=>rep.record_skip(&m,"扫描",why,&local.name),
                        Err(e)=>{rep.failed+=1;eprintln!("[索引] {} {} {}",rep.handle,m.key(),e);}
                    }
                }
                Ok(None)=>{
                    if m.url.is_none(){rep.unavailable+=1;continue}
                    if let Some(&position)=group_index.get(&m.asset) {
                        plan.groups[position].push(m);
                    }else{
                        if m.kind==Kind::Image{rep.queued_images+=1;}else{rep.queued_videos+=1;}
                        group_index.insert(m.asset.clone(),plan.groups.len());
                        plan.groups.push(vec![m]);
                    }
                    rep.planned_media_refs+=1;
                }
                Err(e)=>{rep.failed+=1;eprintln!("[索引] {} {} {}",rep.handle,m.key(),e);}
            }
        }
        Ok(())
    })();
    if let Err(e)=outcome {plan.report.stop_reason=e.to_string();plan.report.scan_end_confirmed=false;}
    let rep=&mut plan.report;
    rep.scan_seconds=detail_seconds+start.elapsed().as_secs_f64();
    println!("[扫描结束] {} | 含媒体推文 {} | 图片 {} | 视频 {} | 已存在 {} | 待下载任务 {} | 无直链 {} | {}",
        rep.handle,rep.media_posts,rep.found_images,rep.found_videos,rep.skipped,rep.queued_images+rep.queued_videos,rep.unavailable,rep.stop_reason);
    plan
}
fn download_account(mut plan:Plan,tx:&Sender<Job>,cancel:&AtomicBool,halt:&AtomicBool,window_size:usize)->Report {
    let start=Instant::now();
    let rep=&mut plan.report;
    let outcome=(||->Result<()> {
        if cancel.load(Ordering::Relaxed)||halt.load(Ordering::Relaxed){
            rep.download_status="任务已停止；未下载剩余清单".into();return Ok(())
        }
        let Some(folder)=plan.folder.as_ref() else{
            rep.download_status=(if rep.detail_unresolved>0{"指定推文未读取成功；无媒体下载任务"}else{"无可用账号目录"}).into();return Ok(())
        };
        let mut index=Index::open(folder.clone())?;
        // Schedule likely longer video jobs early (stable within each type).
        plan.groups.sort_by_key(|g|if g[0].kind==Kind::Video{0}else{1});
        let total=plan.groups.len();
        let mut window=Window::new(total,window_size);
        let (out_tx,out_rx)=unbounded::<(Media,Result<download::Downloaded>)>();
        let mut out_tx=Some(out_tx);
        let mut aliases=HashMap::new();
        loop {
            while !cancel.load(Ordering::Relaxed)&&!halt.load(Ordering::Relaxed) {
                let Some(pos)=window.next_slot() else{break};
                let group=&plan.groups[pos];
                let m=group[0].clone();
                aliases.insert(m.asset.clone(),&group[1..]);
                tx.send(Job{media:m,folder:folder.clone(),result:out_tx.as_ref().context("下载结果通道已关闭")?.clone()}).map_err(|_|anyhow!("下载线程池已关闭"))?;
            }
            if window.all_submitted()||cancel.load(Ordering::Relaxed)||halt.load(Ordering::Relaxed){
                // Disconnect when no further submissions: a crashed worker cannot leave a
                // retained sender hiding a missing result indefinitely.
                drop(out_tx.take());
            }
            if window.inflight()==0{break}
                let (m,answer)=out_rx.recv().map_err(|_|anyhow!("下载线程返回中断"))?;
                let other=aliases.remove(&m.asset).unwrap_or(&[]);
                match answer.and_then(|data|finalize_download(&mut index,&m,data)) {
                    Ok((reason,name))=>{
                        if let Some(why)=reason{
                            rep.record_skip(&m,"下载",why,&name);
                        }else{
                            if m.kind==Kind::Image{rep.saved_images+=1}else{rep.saved_videos+=1}
                            println!("[下载] {} 保存 {}",rep.handle,name);
                        }
                        if !other.is_empty(){
                            match index.lookup(&m){
                                Ok(Some(local))=>for alias in other {
                                    match index.remember(alias,&local) {
                                        Ok(())=>rep.record_skip(alias,"下载",SkipReason::BatchAlias,&local.name),
                                        Err(e)=>{rep.failed+=1;eprintln!("[索引] {} {}",rep.handle,e);}
                                    }
                                },
                                Ok(None)=>rep.failed+=other.len(),
                                Err(e)=>{rep.failed+=other.len();eprintln!("[索引] {} {}",rep.handle,e);}
                            }
                        }
                    }
                    Err(e)=>{rep.failed+=1+other.len();eprintln!("[下载] {} {} 失败：{}",rep.handle,m.key(),e);}
                }
                window.finish();
                println!("[下载进度] {} 任务 {}/{} | 新图 {} 新视频 {} | 扫描跳过 {} 下载跳过 {} | 失败 {}",rep.handle,window.completed(),total,rep.saved_images,rep.saved_videos,rep.skip_scan,rep.skip_download,rep.failed);
        }
        let finished=window.completed();
        rep.download_status=if finished<total{"下载被中断".into()}else if rep.failed>0||rep.unavailable>0{"清单处理完毕，存在失败或无直链".into()}else if total==0{"没有待下载文件".into()}else{"清单全部处理完毕".into()};
        let verified=rep.scan_end_confirmed&&rep.parse_errors==0&&rep.failed==0&&rep.unavailable==0&&finished==total&&!cancel.load(Ordering::Relaxed)&&!halt.load(Ordering::Relaxed);
        if rep.task_mode!="post"{index.set_complete(verified)?;}
        Ok(())
    })();
    if let Err(e)=outcome{rep.download_status=format!("下载阶段错误：{e}");}
    rep.unattempted=rep.found.saturating_sub(rep.saved_images+rep.saved_videos+rep.skipped+rep.failed+rep.unavailable);
    rep.download_seconds=start.elapsed().as_secs_f64();
    println!("[任务结束] {} | 共发现 {} 张图 + {} 个视频 | 新保存图 {} 视频 {} | 跳过 {} | 失败 {} | 无直链 {} | 未处理 {} | {} | 扫描：{}",
        rep.handle,rep.found_images,rep.found_videos,rep.saved_images,rep.saved_videos,rep.skipped,rep.failed,rep.unavailable,rep.unattempted,rep.download_status,rep.stop_reason);
    println!("[跳过汇总] {} | 扫描阶段 {} 下载阶段 {} | {}",rep.handle,rep.skip_scan,rep.skip_download,rep.skip_summary());
    plan.report
}
fn safe_csv(value:&str)->String{if value.chars().next().map(|c|matches!(c,'='|'+'|'-'|'@')).unwrap_or(false){format!("'{value}")}else{value.to_string()}}
fn save_skip_details(path:&Path,reports:&[Report])->Result<()>{
    let mut file=fs::File::create(path)?;
    file.write_all(b"\xef\xbb\xbf")?;
    let mut writer=csv::Writer::from_writer(file);
    writer.write_record(["账号","阶段","推文及媒体序号","类型","原因代码","跳过原因","保留文件名","所在文件夹"])?;
    for r in reports {
        for d in &r.skip_details {
            writer.write_record([
                safe_csv(&r.handle),d.phase.clone(),d.media_key.clone(),d.kind.clone(),
                d.reason.code().to_string(),d.reason.label().to_string(),
                safe_csv(&d.retained_filename),safe_csv(&r.folder),
            ])?;
        }
    }
    writer.flush()?;
    Ok(())
}
fn save_report(root:&Path,mut reports:Vec<Report>,metrics:&Metrics,elapsed:f64,download_elapsed:f64)->Result<()>{
    let dir=root.join(".x_rust_manager");fs::create_dir_all(&dir)?;
    let stamp=Local::now().format("%Y%m%d_%H%M%S_%3f").to_string();
    let csv_path=dir.join(format!("report_{stamp}.csv"));
    let mut file=fs::File::create(&csv_path)?;file.write_all(b"\xef\xbb\xbf")?;
    let mut writer=csv::Writer::from_writer(file);
    reports.sort_by(|a,b|a.handle.cmp(&b.handle));
    for r in &reports {
        let mut row=r.clone();
        row.handle=safe_csv(&row.handle);row.label=safe_csv(&row.label);row.folder=safe_csv(&row.folder);row.stop_reason=safe_csv(&row.stop_reason);row.download_status=safe_csv(&row.download_status);row.replies_status=safe_csv(&row.replies_status);
        writer.serialize(row)?;
    }
    writer.flush()?;
    let skip_path=dir.join(format!("skip_details_{stamp}.csv"));
    save_skip_details(&skip_path,&reports)?;
    let wire=metrics.wire_bytes.load(Ordering::Relaxed);
    let valid=metrics.bytes.load(Ordering::Relaxed);
    let avg_wire=wire as f64/1_048_576.0/download_elapsed.max(0.001);
    let avg_valid=valid as f64/1_048_576.0/download_elapsed.max(0.001);
    let summary=serde_json::json!({"download_peak":metrics.peak.load(Ordering::SeqCst),"download_attempts":metrics.requests.load(Ordering::Relaxed),
        "received_bytes":valid,"wire_received_bytes":wire,"elapsed_seconds":elapsed,"download_phase_seconds":download_elapsed,"avg_network_mib_s":avg_wire,"avg_validated_mib_s":avg_valid,"accounts":reports});
    fs::write(dir.join(format!("performance_{stamp}.json")),serde_json::to_vec_pretty(&summary)?)?;
    println!("实际下载峰值：{} | 请求尝试 {} | 接收 {:.2} MiB | 总耗时 {:.2}s",
        metrics.peak.load(Ordering::SeqCst),metrics.requests.load(Ordering::Relaxed),metrics.bytes.load(Ordering::Relaxed) as f64/1048576.0,elapsed);
    println!("下载阶段耗时 {:.2}s | 网络接收 {:.2} MiB | 平均网络 {:.2} MiB/s | 平均校验通过 {:.2} MiB/s",
        download_elapsed,wire as f64/1_048_576.0,avg_wire,avg_valid);
    println!("报告：{}",csv_path.display());
    println!("跳过明细：{}",skip_path.display());Ok(())
}
fn main_inner()->Result<()>{
    let mut cfg=load_config()?;
    let mut user_inputs=Vec::new();let mut check=false;let mut args=env::args().skip(1);
    while let Some(arg)=args.next(){
        match arg.as_str(){
            "--dir"=>cfg.save_dir=args.next().context("--dir 缺少目录")?,
            "--accounts"|"--posts"|"--targets"=>user_inputs.push(args.next().context("缺少账号或推文链接列表")?),
            "--full"=>cfg.mode="full".into(),
            "--incremental"=>cfg.mode="incremental".into(),
            "--fast"=>cfg.mode="fast".into(),
            "--check"=>check=true,
            "--no-replies"=>cfg.include_replies=false,
            "--help"|"-h"=>{println!("x_rust_media [--targets \"cat@test1,https://x.com/test2/status/123\"] [--dir D:/PIC] [--full|--incremental|--fast] [--no-replies] [--check]");return Ok(())}
            _=>bail!("未知参数：{arg}"),
        }
    }
    let text=if !user_inputs.is_empty(){user_inputs.join(",")}else if !cfg.accounts.trim().is_empty(){cfg.accounts.clone()}else{
        print!("输入账号或推文链接（可混合，逗号分隔）：");io::stdout().flush()?;
        let mut s=String::new();io::stdin().read_line(&mut s)?;s
    };
    let (accounts,posts)=parse_inputs(&text)?;
    let root=PathBuf::from(&cfg.save_dir);
    println!("X Rust Media V0.6.0 | 保存目录 {} | 账号 {} | 指定推文 {} | 账号并发 {} | 下载并发 {} | 模式 {}",
        root.display(),accounts.len(),posts.len(),cfg.account_workers,cfg.download_workers,cfg.mode);
    println!("回复补扫：{}",if cfg.include_replies{"开启（需授权 API Token）"}else{"关闭"});
    if check{
        for a in &accounts{println!("{}@{}",a.label.as_deref().unwrap_or("[自动显示名]"),a.handle);}
        for p in &posts{println!("指定推文 {} | 链接作者 {}",p.id,p.handle.as_deref().unwrap_or("待确认"));}
        println!("配置检查完成；没有网络请求，也未写入媒体。");return Ok(())
    }
    if cfg.mode=="fast"{println!("V0.6 不再提前跳过旧分页；fast 按全扫描处理。");}
    println!("分页安全上限 {}；连续无新增媒体 {} 页即停止。",cfg.max_pages,cfg.no_progress_pages);
    let templates:ApiTemplates=serde_json::from_str(
        &fs::read_to_string("api_template.json").context("需要本地已授权的 api_template.json；发行包不包含真实凭据")?
    ).context("api_template.json 格式无效")?;
    let reply_api=if cfg.include_replies&&!accounts.is_empty() {
        match env::var("X_MEDIA_API_TOKEN") {
            Ok(token) if !token.trim().is_empty()=>Some(Arc::new(replies::RepliesApi::new(make_client(&cfg,true)?,token.trim().to_owned()))),
            _=>{println!("未配置 X_MEDIA_API_TOKEN：原媒体扫描可继续，回复补扫将报告未执行。");None}
        }
    }else{None};
    let cancel=Arc::new(AtomicBool::new(false));let halt=Arc::new(AtomicBool::new(false));
    let signal=cancel.clone();ctrlc::set_handler(move||{signal.store(true,Ordering::Relaxed);eprintln!("收到停止请求，正在清理未完成下载…");})?;
    let api=Arc::new(Api::new(make_client(&cfg,true)?,cfg.cookie.trim(),templates,halt.clone())?);
    // The worker/config structure does not retain the Cookie; headers live only in the API client.
    cfg.cookie.clear();
    let client=make_client(&cfg,false)?;
    fs::create_dir_all(&root)?;
    let meta=root.join(".x_rust_manager");fs::create_dir_all(&meta)?;
    let lock=fs::OpenOptions::new().read(true).write(true).create(true).open(meta.join("run.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock).map_err(|_|anyhow!("同一个根目录已有程序运行，请勿同时启动两个进程"))?;
    let started=Instant::now();
    println!("========== 阶段 1/2：读取指定推文及扫描账号，仅统计，不下载 ==========");
    let (work,failed_posts)=prepare_work(accounts,posts,&cfg,&api,&cancel,&halt);
    let queue=Arc::new(Mutex::new(VecDeque::from(work)));
    let plans=Arc::new(Mutex::new(failed_posts));
    thread::scope(|scope|{
        for _ in 0..cfg.account_workers {
            let (q,p,api,stop,halt)=(queue.clone(),plans.clone(),api.clone(),cancel.clone(),halt.clone());
            let root=&root;let cfg=&cfg;let reply_api=reply_api.clone();
            scope.spawn(move||loop {
                let Some(a)=q.lock().unwrap().pop_front() else{break};
                let plan=scan_work(a,root,cfg,&api,reply_api.as_deref(),&stop,&halt);
                p.lock().unwrap().push(plan);
            });
        }
    });
    // Every account's scan is finished before the first media download job.
    let mut plans=std::mem::take(&mut *plans.lock().unwrap());
    plans.sort_by(|a,b|a.report.handle.cmp(&b.report.handle));
    let totals=plans.iter().fold((0usize,0usize,0usize,0usize,0usize,0usize,0usize),|a,p|{
        let r=&p.report;(a.0+r.media_posts,a.1+r.found_images,a.2+r.found_videos,a.3+r.skipped,a.4+r.queued_images,a.5+r.queued_videos,a.6+r.unavailable)
    });
    println!("========== 扫描汇总（下载前） ==========");
    for p in &plans {
        let r=&p.report;
        println!("{} | 模式 {} | 指定推文 {} | 主页推文数 {} | 实际扫描推文 {} | 含媒体推文 {} | 图片 {} | 视频 {} | 已存在 {} | 待下载图 {} 视频 {} | 无直链 {} | {}",
            r.handle,r.task_mode,if r.requested_post_ids.is_empty(){"-"}else{r.requested_post_ids.as_str()},r.profile_total_posts.map(|x|x.to_string()).unwrap_or_else(||"未知".into()),r.scanned_posts,r.media_posts,r.found_images,r.found_videos,r.skipped,r.queued_images,r.queued_videos,r.unavailable,r.stop_reason);
    }
    println!("指定推文未获取成功：{}",plans.iter().map(|p|p.report.detail_unresolved).sum::<usize>());
    println!("合计：含媒体推文 {} | 图片 {} | 视频 {} | 已存在 {} | 待下载图片 {} 视频 {} | 无直链 {}",totals.0,totals.1,totals.2,totals.3,totals.4,totals.5,totals.6);
    println!("========== 阶段 2/2：按固定清单下载；不再分页 ==========");
    let download_started=Instant::now();
    let window_size=cfg.download_workers*2;
    println!("全局下载并发 {} | 每账号滚动窗口 {} | 视频优先调度",cfg.download_workers,window_size);
    let max=cfg.max_file_mb*1024*1024;let attempts=cfg.download_attempts;
    let queue=Arc::new(Mutex::new(VecDeque::from(plans)));
    let results=Arc::new(Mutex::new(Vec::new()));
    let metrics=Arc::new(Metrics::default());
    let (tx,rx)=bounded::<Job>(cfg.download_workers*2);
    let mut handles=Vec::new();
    let (monitor_stop,monitor_rx)=bounded::<()>(1);
    let monitor_metrics=metrics.clone();
    let workers=cfg.download_workers;
    let monitor_handle=thread::spawn(move||download::monitor(monitor_metrics,workers,monitor_rx));
    for _ in 0..cfg.download_workers{
        let (rx,c,s,h,m)=(rx.clone(),client.clone(),cancel.clone(),halt.clone(),metrics.clone());
        handles.push(thread::spawn(move||download::worker(rx,c,max,attempts,s,h,m)));
    }
    drop(rx);
    thread::scope(|scope|{
        for _ in 0..cfg.account_workers {
            let (q,r,tx,stop,halt)=(queue.clone(),results.clone(),tx.clone(),cancel.clone(),halt.clone());
            scope.spawn(move||loop {
                let Some(plan)=q.lock().unwrap().pop_front() else{break};
                let report=download_account(plan,&tx,&stop,&halt,window_size);
                r.lock().unwrap().push(report);
            });
        }
    });
    drop(tx);
    for h in handles {h.join().map_err(|_|anyhow!("下载线程异常退出"))?;}
    let download_elapsed=download_started.elapsed().as_secs_f64();
    let _=monitor_stop.send(());
    monitor_handle.join().map_err(|_|anyhow!("下载统计线程异常退出"))?;
    let reports=std::mem::take(&mut *results.lock().unwrap());
    println!("========== 全部任务处理结束 ==========");
    let finals=reports.iter().fold((0usize,0usize,0usize,0usize,0usize,0usize),|a,r|
        (a.0+r.saved_images,a.1+r.saved_videos,a.2+r.skipped,a.3+r.failed,a.4+r.unavailable,a.5+r.unattempted));
    println!("新保存图片 {} | 新保存视频 {} | 重复跳过 {} | 失败 {} | 无直链 {} | 未处理 {}",finals.0,finals.1,finals.2,finals.3,finals.4,finals.5);
    println!("========== 跳过原因合计 ==========");
    for reason in SkipReason::ALL {
        let count:usize=reports.iter().map(|r|r.reason_count(reason)).sum();
        println!("{}：{}",reason.label(),count);
    }
    if reports.iter().any(|r|!r.scan_end_confirmed||r.parse_errors>0){
        println!("有账号未获得明确末页、指定推文读取失败或存在解析异常。详情见报告。");
    }
    save_report(&root,reports,&metrics,started.elapsed().as_secs_f64(),download_elapsed)?;
    fs2::FileExt::unlock(&lock)?;
    Ok(())
}
fn main(){
    if let Err(e)=main_inner(){eprintln!("运行失败：{e:#}");std::process::exit(1)}
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn handles(){
        let a=parse_accounts("猫咪大王@test1,Dog@test2,@test3,TEST1").unwrap();
        assert_eq!(a.len(),3);assert_eq!(a[0].label.as_deref(),Some("猫咪大王"));assert_eq!(a[2].handle,"test3");
        assert!(parse_accounts("cat@../bad").is_err());
    }
    #[test]
    fn skip_counts_and_details_agree(){
        let a=Account{label:Some("Cat".into()),handle:"test".into()};
        let mut rep=Report::new(&a);
        let mut media=Media{id:"1800000000000000001".into(),pos:1,date:"240601".into(),kind:Kind::Image,url:None,asset:"img:fixture".into()};
        for (i,reason) in SkipReason::ALL.into_iter().enumerate(){
            media.pos=i+1;
            rep.record_skip(&media,if i<3{"扫描"}else{"下载"},reason,"Cat@test_240601_1800000000000000001_01.jpg");
        }
        assert_eq!(rep.skipped,5);
        assert_eq!(rep.skip_scan,3);
        assert_eq!(rep.skip_download,2);
        assert_eq!(rep.skip_details.len(),5);
        assert!(SkipReason::ALL.iter().all(|&reason|rep.reason_count(reason)==1));
        let folder=tempfile::tempdir().unwrap();
        let path=folder.path().join("details.csv");
        save_skip_details(&path,&[rep]).unwrap();
        let mut reader=csv::Reader::from_path(&path).unwrap();
        let rows=reader.records().collect::<std::result::Result<Vec<_>,_>>().unwrap();
        assert_eq!(rows.len(),5);
        for (row,reason) in rows.iter().zip(SkipReason::ALL){
            assert_eq!(row.get(4),Some(reason.code()));
            assert_eq!(row.get(5),Some(reason.label()));
        }
    }

    #[test]
    fn finalize_identical_file_reports_sha256(){
        let folder=tempfile::tempdir().unwrap();
        let old=folder.path().join("arbitrary-name.jpg");
        let bytes=b"\xff\xd8\xfffixture\xff\xd9";
        fs::write(&old,bytes).unwrap();
        let mut index=Index::open(folder.path().to_path_buf()).unwrap();
        let media=Media{id:"1800000000000000001".into(),pos:1,date:"240601".into(),kind:Kind::Image,url:None,asset:"img:fixture".into()};
        assert!(index.lookup_with_reason(&media).unwrap().is_none());
        let mut temp=tempfile::NamedTempFile::new_in(folder.path()).unwrap();
        temp.write_all(bytes).unwrap();
        temp.as_file().sync_all().unwrap();
        let data=download::Downloaded{temp,size:bytes.len() as u64,digest:storage::sha_file(&old).unwrap(),extension:"jpg".into()};
        let (reason,name)=finalize_download(&mut index,&media,data).unwrap();
        assert_eq!(reason,Some(SkipReason::Sha256));
        assert_eq!(name,"arbitrary-name.jpg");
        assert_eq!(fs::read(&old).unwrap().as_slice(),&bytes[..]);
        assert_eq!(index.lookup_with_reason(&media).unwrap().unwrap().1,SkipReason::PostIndex);
    }

    #[test]fn mixed_inputs_deduplicate_by_post_id(){
        let (a,p)=parse_inputs("Cat@test1,https://x.com/test1/status/123?s=20,https://twitter.com/test1/status/123/photo/1,@test2").unwrap();
        assert_eq!(a.len(),2);assert_eq!(p.len(),1);assert_eq!(p[0].id,"123");
        assert!(parse_inputs("https://example.org/u/status/123").is_err());
        assert_eq!(parse_inputs("https://x.com/i/web/status/456").unwrap().0.len(),0);
    }

}
