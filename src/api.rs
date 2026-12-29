use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, FixedOffset, Utc};
use reqwest::{blocking::Client, header::{HeaderMap, HeaderValue, AUTHORIZATION, COOKIE, REFERER, USER_AGENT}, Url};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashSet, sync::{Arc, atomic::{AtomicBool, Ordering}}};

#[derive(Deserialize)]
pub struct Template {
    pub endpoint: String,
    pub variables: Value,
    pub features: Value,
    pub field_toggles: Option<Value>,
}
#[derive(Deserialize)]
pub struct ApiTemplates {
    pub authorization: String,
    pub user_agent: String,
    pub user: Template,
    pub media: Template,
    pub detail: Template,
}
#[derive(Clone, Debug)]
pub struct Profile {
    pub id: String,
    pub handle: String,
    pub name: String,
    pub statuses_count: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Image, Video }
#[derive(Clone, Debug)]
pub struct Media {
    pub id: String,
    pub pos: usize,
    pub date: String,
    pub kind: Kind,
    pub url: Option<String>,
    pub asset: String,
}
impl Media {
    pub fn key(&self) -> String { format!("{}_{:02}",self.id,self.pos) }
}
#[derive(Debug,Default)]
pub struct Page {
    pub items: Vec<Media>,
    pub cursor: Option<String>,
    pub terminal: bool,
    pub parse_errors: usize,
    pub post_ids: HashSet<String>,
    pub media_post_ids: HashSet<String>,
}
pub struct Api {
    client: Client,
    headers: HeaderMap,
    templates: ApiTemplates,
    halt: Arc<AtomicBool>,
}

fn endpoint_ok(value: &str) -> bool {
    Url::parse(value).map(|u| u.scheme()=="https" && u.username().is_empty() && u.password().is_none() &&
        matches!(u.host_str(), Some("twitter.com"|"x.com")) && u.port_or_known_default()==Some(443) &&
        u.path().starts_with("/i/api/graphql/") && u.query().is_none()).unwrap_or(false)
}
pub fn cookie_headers(cookie: &str, template: &ApiTemplates) -> Result<HeaderMap> {
    if cookie.contains('\n') || cookie.contains('\r') {bail!("Cookie 格式无效：不能含换行");}
    let mut auth=false;
    let mut ct0=None;
    for part in cookie.split(';') {
        if let Some((k,v))=part.trim().split_once('=') {
            if k=="auth_token" && !v.trim().is_empty(){auth=true;}
            if k=="ct0" && !v.trim().is_empty(){ct0=Some(v.trim());}
        }
    }
    if !auth || ct0.is_none(){bail!("请在本地 settings.json 填入有效 auth_token 和 ct0；不要发给他人。");}
    if template.authorization.trim().is_empty(){bail!("缺少经授权的 API 请求配置");}
    let mut h=HeaderMap::new();
    // The original supplied web-client header is retained. Session credentials never go to media CDNs.
    h.insert(COOKIE,HeaderValue::from_str(cookie).map_err(|_|anyhow!("Cookie 含无效字符"))?);
    h.insert("x-csrf-token",HeaderValue::from_str(ct0.unwrap()).map_err(|_|anyhow!("ct0 格式无效"))?);
    h.insert(AUTHORIZATION,HeaderValue::from_str(&template.authorization).map_err(|_|anyhow!("原请求模板授权头格式无效"))?);
    h.insert(USER_AGENT,HeaderValue::from_str(&template.user_agent).map_err(|_|anyhow!("User-Agent 格式无效"))?);
    Ok(h)
}
impl Api {
    pub fn new(client: Client, cookie: &str, templates: ApiTemplates, halt: Arc<AtomicBool>) -> Result<Self> {
        if !endpoint_ok(&templates.user.endpoint)||!endpoint_ok(&templates.media.endpoint)||!endpoint_ok(&templates.detail.endpoint){bail!("API 模板地址不在允许的 X 域名范围");}
        let headers=cookie_headers(cookie,&templates)?;
        Ok(Self{client,headers,templates,halt})
    }
    fn request(&self, t: &Template, vars: Value, handle: &str) -> Result<Value> {
        if self.halt.load(Ordering::Relaxed){bail!("任务已停止或 X 已限制访问");}
        let mut query=vec![("variables",serde_json::to_string(&vars)?),("features",serde_json::to_string(&t.features)?)];
        if let Some(v)=&t.field_toggles {query.push(("fieldToggles",serde_json::to_string(v)?));}
        let response=self.client.get(&t.endpoint).headers(self.headers.clone())
            .header(REFERER,format!("https://twitter.com/{handle}"))
            .query(&query).send().map_err(|_|anyhow!("X 接口网络请求失败或超时"))?;
        let status=response.status().as_u16();
        if matches!(status,401|403|429){
            self.halt.store(true,Ordering::Relaxed);
            bail!("X 接口 HTTP {status}：会话无效、访问受限或达到限额；已停止新增 API 请求");
        }
        if status!=200 {bail!("X 接口 HTTP {status}");}
        let value:Value=response.json().map_err(|_|anyhow!("X 接口返回非 JSON，可能接口已变更"))?;
        if let Some(errors)=value.get("errors").and_then(Value::as_array) {
            if !errors.is_empty(){
                for error in errors {
                    if matches!(error.get("code").and_then(Value::as_i64),Some(32|88|89|326)){
                        self.halt.store(true,Ordering::Relaxed);
                    }
                }
                bail!("X 返回 API 错误；本次请求停止（不尝试绕过限制）");
            }
        }
        Ok(value)
    }
    pub fn profile(&self, handle: &str)->Result<Profile>{
        let mut vars=self.templates.user.variables.clone();
        vars["screen_name"]=Value::String(handle.to_string());
        let v=self.request(&self.templates.user,vars,handle)?;
        let user=v.pointer("/data/user/result").context("未取得用户信息；账号不存在、不可访问或接口结构已变化")?;
        let id=user.get("rest_id").and_then(Value::as_str).context("用户数字 ID 缺失")?.to_string();
        if id.is_empty()||!id.bytes().all(|b|b.is_ascii_digit()){bail!("用户数字 ID 格式无效");}
        let actual=text_at(user,&["/core/screen_name","/legacy/screen_name","/screen_name"]).unwrap_or(handle);
        if !actual.eq_ignore_ascii_case(handle){bail!("返回账号与输入不一致，已停止以防错误归档");}
        let name=text_at(user,&["/core/name","/legacy/name","/name"]).unwrap_or("").to_string();
        let statuses_count=user.pointer("/legacy/statuses_count").and_then(Value::as_u64)
            .or_else(||user.pointer("/public_metrics/tweet_count").and_then(Value::as_u64));
        Ok(Profile{id,handle:actual.to_string(),name,statuses_count})
    }
    pub fn post(&self, target:&PostRequest)->Result<(Profile,Page)>{
        let mut vars=self.templates.detail.variables.clone();
        vars["focalTweetId"]=Value::String(target.id.clone());
        vars["cursor"]=Value::String(String::new()); // first detail response only
        let referer=match &target.handle {
            Some(h)=>format!("{h}/status/{}",target.id),
            None=>format!("i/web/status/{}",target.id),
        };
        let v=self.request(&self.templates.detail,vars,&referer)?;
        parse_post(&v,&target.id)
    }
    pub fn page(&self, profile:&Profile,cursor:Option<&str>)->Result<Page>{
        let mut vars=self.templates.media.variables.clone();
        vars["userId"]=Value::String(profile.id.clone());
        if let Some(c)=cursor {vars["cursor"]=Value::String(c.to_string());}
        else if let Some(obj)=vars.as_object_mut(){obj.remove("cursor");}
        let v=self.request(&self.templates.media,vars,&profile.handle)?;
        parse_page(&v,profile)
    }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct PostRequest {
    pub handle:Option<String>,
    pub id:String,
}
fn valid_handle(h:&str)->bool{
    !h.is_empty()&&h.len()<=15&&h.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')
}
impl PostRequest {
    pub fn parse(raw:&str)->Result<Self>{
        let owned;
        let raw=if raw.starts_with("x.com/")||raw.starts_with("twitter.com/")||raw.starts_with("www.x.com/")||raw.starts_with("www.twitter.com/")||raw.starts_with("mobile.twitter.com/"){
            owned=format!("https://{raw}");owned.as_str()
        }else{raw};
        let u=Url::parse(raw).map_err(|_|anyhow!("推文链接格式错误"))?;
        if u.scheme()!="https"||!u.username().is_empty()||u.password().is_some()||u.port_or_known_default()!=Some(443)||
            !matches!(u.host_str(),Some("x.com"|"twitter.com"|"www.x.com"|"www.twitter.com"|"mobile.twitter.com")){
            bail!("仅支持 X/Twitter 的 HTTPS 推文链接");
        }
        let path=u.path().trim_end_matches('/');
        let parts:Vec<_>=path.split('/').skip(1).collect();
        let (handle,id,tail)=match parts.as_slice(){
            ["i","web","status",id,tail @ ..]=>(None,*id,tail),
            ["i","status",id,tail @ ..]=>(None,*id,tail),
            [h,"status",id,tail @ ..] if valid_handle(h)=>(Some((*h).to_string()),*id,tail),
            _=>bail!("请输入包含 /status/推文ID 的链接"),
        };
        if id.is_empty()||id.len()>25||!id.bytes().all(|b|b.is_ascii_digit()){
            bail!("推文ID格式无效");
        }
        if !tail.is_empty()&& !matches!(tail,["photo"|"video",n] if !n.is_empty()&&n.bytes().all(|b|b.is_ascii_digit())){
            bail!("不支持该推文链接路径");
        }
        Ok(Self{handle,id:id.to_string()})
    }
}
/// Select the exact requested post from the detail response. Never descend into
/// quote/retweet bodies or other tweets' results, and never follow reply cursors.
pub fn parse_post(value:&Value,id:&str)->Result<(Profile,Page)>{
    let mut stack=Vec::new();
    if let Some(root)=value.pointer("/data/threaded_conversation_with_injections_v2/instructions"){
        stack.push(root);
    }
    if let Some(root)=value.pointer("/data/tweetResult/result").or_else(||value.pointer("/data/tweet_result/result")){
        stack.push(root);
    }
    let mut visited=0usize;
    let mut found=None;
    while let Some(v)=stack.pop(){
        visited+=1;
        if visited>250_000{bail!("推文详情响应结构超出安全范围")}
        match v{
            Value::Array(items)=>stack.extend(items.iter().rev()),
            Value::Object(o)=>{
                if o.contains_key("promotedMetadata")||o.get("entryId").and_then(Value::as_str).map(|s|s.contains("promoted-tweet")).unwrap_or(false){continue}
                let wrapped=v.get("tweet").unwrap_or(v);
                if let Some(actual)=text_at(wrapped,&["/rest_id","/legacy/id_str"]){
                    if wrapped.get("legacy").is_some()&&actual==id{found=Some(wrapped);break}
                    // A tweet container is a boundary, not a route into quoted/reposted content.
                    if wrapped.get("legacy").is_some()||wrapped.get("__typename").and_then(Value::as_str).map(|x|x.starts_with("Tweet")).unwrap_or(false){continue}
                }
                if let Some(t)=v.pointer("/tweet_results/result"){
                    let tweet=t.get("tweet").unwrap_or(t);
                    if text_at(tweet,&["/rest_id","/legacy/id_str"])==Some(id)&&tweet.get("legacy").is_some(){found=Some(tweet);break}
                    continue;
                }
                let mut children:Vec<_>=o.iter().filter(|(k,_)|!matches!(k.as_str(),"quoted_status_result"|"retweeted_status_result"|"card"|"user_results"|"core"|"legacy"|"quoted_status"|"retweeted_status")).map(|(_,v)|v).collect();
                children.reverse();stack.extend(children);
            }
            _=>{}
        }
    }
    let tweet=found.context("未取得指定推文详情：可能已删除、不可访问或接口发生变化；不会改为下载整个账号")?;
    let user=tweet.pointer("/core/user_results/result").context("指定推文缺少作者资料，无法安全归档")?;
    let handle=text_at(user,&["/core/screen_name","/legacy/screen_name","/screen_name"]).context("指定推文作者 Handle 缺失")?;
    if !valid_handle(handle){bail!("指定推文作者 Handle 无效")}
    let user_id=text_at(user,&["/rest_id","/legacy/id_str"]).or_else(||text_at(tweet,&["/legacy/user_id_str"])).context("指定推文作者 ID 缺失")?;
    if user_id.is_empty()||!user_id.bytes().all(|b|b.is_ascii_digit()){bail!("指定推文作者 ID 无效")}
    if let Some(legacy_id)=text_at(tweet,&["/legacy/user_id_str"]){if legacy_id!=user_id{bail!("指定推文作者资料不一致")}}
    let name=text_at(user,&["/core/name","/legacy/name","/name"]).unwrap_or(handle);
    let statuses_count=user.pointer("/legacy/statuses_count").and_then(Value::as_u64);
    let profile=Profile{id:user_id.into(),handle:handle.into(),name:name.into(),statuses_count};
    let mut page=Page::default();
    parse_tweet(tweet,&profile,&mut page,&mut HashSet::new());
    if !page.post_ids.contains(id){bail!("指定推文不是可解析的本人发布内容（例如转推），不下载其他推文")}
    if page.parse_errors>0{bail!("指定推文媒体结构解析异常；未将其当作无媒体")}
    page.terminal=true;
    Ok((profile,page))
}
fn text_at<'a>(v:&'a Value, paths:&[&str])->Option<&'a str>{
    paths.iter().find_map(|p|v.pointer(p).and_then(Value::as_str).filter(|s|!s.is_empty()))
}
pub fn media_url(raw:&str,kind:Kind)->Option<Url>{
    let mut u=Url::parse(raw).ok()?;
    if u.scheme()!="https"||!u.username().is_empty()||u.password().is_some()||u.port_or_known_default()!=Some(443){return None}
    let path=u.path();
    match kind{
        Kind::Image if u.host_str()==Some("pbs.twimg.com") &&
            path.starts_with("/media/") && path.rsplit('/').next().map(|x|!x.is_empty()&&x.bytes().all(|c|c.is_ascii_alphanumeric()||b"_.-".contains(&c))).unwrap_or(false) =>{
            let pairs:Vec<(String,String)>=u.query_pairs().filter(|(k,_)|k.as_ref()!="name").map(|(k,v)|(k.into_owned(),v.into_owned())).collect();
            u.set_query(None);
            {let mut q=u.query_pairs_mut();q.extend_pairs(pairs);q.append_pair("name","orig");}
        }
        Kind::Video if u.host_str()==Some("video.twimg.com") && path.to_ascii_lowercase().ends_with(".mp4")=>{}
        _=>return None,
    }
    u.set_fragment(None);Some(u)
}
pub fn asset_key(url:&str,kind:Kind)->Option<String>{
    let u=media_url(url,kind)?;
    let p=u.path();
    if kind==Kind::Image{
        let last=p.rsplit('/').next()?;
        let stem=match last.rsplit_once('.') {
            Some((base,ext)) if matches!(ext.to_ascii_lowercase().as_str(),"jpg"|"jpeg"|"png"|"gif"|"webp"|"avif")=>base,
            _=>last,
        };
        return Some(format!("img:{stem}"));
    }
    let parts:Vec<_>=p.split('/').filter(|s|!s.is_empty()).collect();
    for w in parts.windows(2){
        if matches!(w[0],"ext_tw_video"|"amplify_video"|"tweet_video") && w[1].bytes().all(|b|b.is_ascii_digit()){
            return Some(format!("video:{}",w[1]));
        }
    }
    Some(format!("video:{p}"))
}
fn post_date(legacy:&Value,id:&str)->Option<String>{
    let date=legacy.get("created_at").and_then(Value::as_str)
        .and_then(|s|DateTime::parse_from_str(s,"%a %b %d %H:%M:%S %z %Y").ok().map(|v|v.with_timezone(&Utc)))
        .or_else(||id.parse::<i64>().ok().and_then(|n|DateTime::<Utc>::from_timestamp_millis((n>>22)+1288834974657)))?;
    if date.timestamp()<1288834974 || date.timestamp()>Utc::now().timestamp()+86400{return None}
    Some(date.with_timezone(&FixedOffset::east_opt(8*3600)?).format("%y%m%d").to_string())
}
fn parse_tweet(value:&Value,profile:&Profile,page:&mut Page,seen:&mut HashSet<String>){
    let tweet=value.get("tweet").unwrap_or(value);
    let Some(leg)=tweet.get("legacy") else {
        // Unavailable/tombstone tweet is not treated as complete history.
        page.parse_errors+=1;return;
    };
    let Some(id)=text_at(tweet,&["/rest_id","/legacy/id_str"]) else {page.parse_errors+=1;return;};
    if id.is_empty()||id.len()>25||!id.bytes().all(|b|b.is_ascii_digit()){page.parse_errors+=1;return;}
    if leg.get("retweeted_status_result").is_some()||leg.get("retweeted_status_id_str").is_some()||tweet.get("retweeted_status_result").is_some()||
       leg.get("full_text").and_then(Value::as_str).map(|s|s.starts_with("RT @")).unwrap_or(false){return;}
    let author_id=text_at(tweet,&["/core/user_results/result/rest_id","/legacy/user_id_str"]);
    let author_handle=text_at(tweet,&["/core/user_results/result/core/screen_name","/core/user_results/result/legacy/screen_name"]);
    if author_id.map(|x|x!=profile.id.as_str()).unwrap_or(false)||author_handle.map(|x|!x.eq_ignore_ascii_case(&profile.handle)).unwrap_or(false){return}
    if author_id.is_none()&&author_handle.is_none(){page.parse_errors+=1;return;}
    page.post_ids.insert(id.to_string());
    let list=leg.pointer("/extended_entities/media").or_else(||leg.pointer("/entities/media")).and_then(Value::as_array);
    let Some(list)=list else{return;};
    if list.iter().any(|m|matches!(m.get("type").and_then(Value::as_str),Some("photo"|"video"|"animated_gif"))){
        page.media_post_ids.insert(id.to_string());
    }
    let Some(date)=post_date(leg,id) else {page.parse_errors+=1;return;};
    for (i,m) in list.iter().enumerate(){
        let kind=match m.get("type").and_then(Value::as_str){
            Some("photo")=>Kind::Image,Some("video"|"animated_gif")=>Kind::Video,_=>continue,
        };
        let url=match kind{
            Kind::Image=>text_at(m,&["/media_url_https","/media_url"]).and_then(|x|media_url(x,kind)).map(|u|u.to_string()),
            Kind::Video=>m.pointer("/video_info/variants").and_then(Value::as_array).and_then(|v|
                v.iter().filter_map(|x|{let u=media_url(x.get("url")?.as_str()?,kind)?;let rate=x.get("bitrate").and_then(Value::as_u64).unwrap_or(0);Some((rate,u))})
                .max_by_key(|(rate,_)|*rate).map(|(_,u)|u.to_string())),
        };
        let pos=i+1;if pos>99 {continue;}
        let key=format!("{id}_{pos:02}");
        if !seen.insert(key.clone()){continue;}
        let asset=url.as_deref().and_then(|u|asset_key(u,kind)).or_else(||text_at(m,&["/id_str","/media_key"]).map(|x|format!("{}:{x}",if kind==Kind::Image{"img"}else{"video"}))).unwrap_or_else(||format!("post:{key}"));
        page.items.push(Media{id:id.to_string(),pos,date:date.clone(),kind,url,asset});
    }
}
pub fn parse_page(value:&Value,profile:&Profile)->Result<Page>{
    let instructions=value.pointer("/data/user/result/timeline_v2/timeline/instructions")
        .or_else(||value.pointer("/data/user/result/timeline/timeline/instructions"))
        .and_then(Value::as_array).context("媒体时间线结构未识别，停止扫描；不将其视为末页")?;
    let mut result=Page::default();
    let mut stack:Vec<&Value>=instructions.iter().rev().collect();
    let mut keys=HashSet::new();
    let mut recognized=false;
    let mut visited=0usize;
    while let Some(v)=stack.pop(){
        visited+=1;if visited>250_000{bail!("响应结构超出安全范围");}
        match v {
            Value::Array(a)=>{stack.extend(a.iter().rev());}
            Value::Object(o)=>{
                if o.get("entryId").and_then(Value::as_str).map(|s|s.contains("promoted-tweet")).unwrap_or(false)||o.contains_key("promotedMetadata"){continue;}
                if let Some(typ)=o.get("type").and_then(Value::as_str){
                    if matches!(typ,"TimelineAddEntries"|"TimelineAddToModule"|"TimelineReplaceEntry"|"TimelineTerminateTimeline"){recognized=true;}
                    if typ=="TimelineTerminateTimeline"&&o.get("direction").and_then(Value::as_str)==Some("Bottom"){result.terminal=true;}
                }
                if o.get("cursorType").and_then(Value::as_str)==Some("Bottom"){
                    if let Some(c)=o.get("value").and_then(Value::as_str).filter(|s|!s.is_empty()){result.cursor=Some(c.to_string());recognized=true;}
                }
                if o.get("entryId").and_then(Value::as_str).map(|s|s.contains("cursor-bottom")).unwrap_or(false){
                    if let Some(c)=v.pointer("/content/value").and_then(Value::as_str).filter(|s|!s.is_empty()){result.cursor=Some(c.to_string());recognized=true;}
                }
                if let Some(t)=o.get("tweet_results").and_then(|x|x.get("result")){
                    recognized=true;parse_tweet(t,profile,&mut result,&mut keys);continue;
                }
                let mut children:Vec<&Value>=o.iter().filter(|(k,_)|!matches!(k.as_str(),"quoted_status_result"|"retweeted_status_result"|"card"|"user_results"|"core")).map(|(_,x)|x).collect();
                children.reverse();stack.extend(children);
            }
            _=>{}
        }
    }
    if !recognized {bail!("没有识别到分页指令或推文内容，接口可能更新");}
    if result.cursor.is_none(){result.terminal=true;}
    result.items.sort_by(|a,b|b.id.len().cmp(&a.id.len()).then_with(||b.id.cmp(&a.id)).then(a.pos.cmp(&b.pos)));
    Ok(result)
}

#[cfg(test)]
mod tests{
    use super::*;
    use serde_json::json;
    #[test] fn parse_fixture(){
        let profile=Profile{id:"100".into(),handle:"test".into(),name:"Cat".into(),statuses_count:Some(10)};
        let tweet=json!({"rest_id":"1800000000000000001","legacy":{"user_id_str":"100","created_at":"Sat Jun 01 08:00:00 +0000 2024","extended_entities":{"media":[{"type":"photo","media_url_https":"https://pbs.twimg.com/media/fixture.jpg?name=small"},{"type":"video","video_info":{"variants":[{"url":"https://video.twimg.com/ext_tw_video/123/low.mp4","bitrate":10},{"url":"https://video.twimg.com/ext_tw_video/123/high.mp4","bitrate":99},{"url":"https://video.twimg.com/test.m3u8"}]}}]}}});
        let data=json!({"data":{"user":{"result":{"timeline_v2":{"timeline":{"instructions":[{"type":"TimelineAddEntries","entries":[{"content":{"itemContent":{"tweet_results":{"result":tweet}}}},{"entryId":"cursor-bottom-1","content":{"value":"next","cursorType":"Bottom"}}]}]}}}}}});
        let p=parse_page(&data,&profile).unwrap();assert_eq!(p.items.len(),2);assert_eq!(p.media_post_ids.len(),1);assert_eq!(p.cursor.as_deref(),Some("next"));
        assert!(p.items[0].url.as_ref().unwrap().contains("name=orig"));assert!(p.items[1].url.as_ref().unwrap().contains("high.mp4"));
    }
    #[test]fn reject_other_hosts(){assert!(media_url("https://example.org/a.mp4",Kind::Video).is_none());}
    #[test]fn post_link_forms_and_rejects_other_hosts(){
        let a=PostRequest::parse("https://x.com/test/status/1800000000000000001/photo/1?s=20").unwrap();
        assert_eq!(a.handle.as_deref(),Some("test"));assert_eq!(a.id,"1800000000000000001");
        assert_eq!(PostRequest::parse("https://twitter.com/i/web/status/123").unwrap().handle,None);
        assert!(PostRequest::parse("https://x.com.evil.test/test/status/123").is_err());
        assert!(PostRequest::parse("https://evil.test/x.com/test/status/123").is_err());
        assert!(PostRequest::parse("https://x.com/test/status/notanid").is_err());
    }
    #[test]fn exact_post_only_highest_mp4_and_original_image(){
        let tweet=json!({"rest_id":"1800000000000000001","core":{"user_results":{"result":{"rest_id":"100","core":{"screen_name":"test","name":"Cat"}}}},"legacy":{"user_id_str":"100","created_at":"Sat Jun 01 08:00:00 +0000 2024","extended_entities":{"media":[{"type":"photo","media_url_https":"https://pbs.twimg.com/media/fixture.jpg?name=small"},{"type":"video","video_info":{"variants":[{"url":"https://video.twimg.com/ext_tw_video/123/low.mp4","bitrate":10},{"url":"https://video.twimg.com/ext_tw_video/123/high.mp4","bitrate":99}]}}]}}});
        let mut reply=tweet.clone();reply["rest_id"]=json!("1800000000000000002");
        let data=json!({"data":{"threaded_conversation_with_injections_v2":{"instructions":[{"entries":[{"content":{"itemContent":{"tweet_results":{"result":reply}}}},{"content":{"itemContent":{"tweet_results":{"result":{"tweet":tweet}}}}},{"entryId":"cursor-bottom-0","content":{"value":"ignore"}}]}]}}});
        let (profile,p)=parse_post(&data,"1800000000000000001").unwrap();
        assert_eq!(profile.handle,"test");assert_eq!(p.items.len(),2);
        assert!(p.items.iter().all(|m|m.id=="1800000000000000001"));
        assert!(p.items[0].url.as_ref().unwrap().contains("name=orig"));
        assert!(p.items[1].url.as_ref().unwrap().contains("high.mp4"));
        assert!(p.cursor.is_none());
        assert!(parse_post(&data,"999").is_err());
    }

}
