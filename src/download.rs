use crate::{api::{media_url,Media},storage::signature};
use anyhow::{anyhow,bail,Result};
use reqwest::blocking::Client;
use sha2::{Digest,Sha256};
use std::{io::{BufWriter,Read,Write},path::PathBuf,sync::{Arc,atomic::{AtomicBool,AtomicUsize,AtomicU64,Ordering}},time::{Duration,Instant}};
use tempfile::NamedTempFile;

pub struct Job{
    pub media:Media,
    pub folder:PathBuf,
    pub result:crossbeam_channel::Sender<(Media,Result<Downloaded>)>,
}
pub struct Downloaded{pub temp:NamedTempFile,pub size:u64,pub digest:String,pub extension:String}
#[derive(Default)]
pub struct Metrics{pub active:AtomicUsize,pub peak:AtomicUsize,pub requests:AtomicUsize,pub bytes:AtomicU64,pub wire_bytes:AtomicU64}
/// A bounded rolling submission window. A slot is freed on each completed result,
/// so a slow video never blocks refill merely because it is in the same batch.
pub struct Window {
    total:usize,limit:usize,next:usize,inflight:usize,completed:usize,
}
impl Window {
    pub fn new(total:usize,limit:usize)->Self{Self{total,limit:limit.max(1),next:0,inflight:0,completed:0}}
    pub fn next_slot(&mut self)->Option<usize>{
        if self.next>=self.total||self.inflight>=self.limit{return None}
        let i=self.next;self.next+=1;self.inflight+=1;Some(i)
    }
    pub fn finish(&mut self){assert!(self.inflight>0);self.inflight-=1;self.completed+=1;}
    pub fn all_submitted(&self)->bool{self.next>=self.total}
    pub fn inflight(&self)->usize{self.inflight}
    pub fn completed(&self)->usize{self.completed}
}
pub fn monitor(metrics:Arc<Metrics>,workers:usize,stop:crossbeam_channel::Receiver<()>){
    let mut previous=metrics.wire_bytes.load(Ordering::Relaxed);
    let mut at=Instant::now();
    while let Err(crossbeam_channel::RecvTimeoutError::Timeout)=stop.recv_timeout(Duration::from_secs(2)){
        let now=Instant::now();
        let bytes=metrics.wire_bytes.load(Ordering::Relaxed);
        let delta=now.duration_since(at).as_secs_f64();
        let speed=(bytes.saturating_sub(previous)) as f64/1_048_576.0/delta.max(0.001);
        println!("[下载速度] 最近 {:.1}s：{:.2} MiB/s | 活跃下载 {}/{} | 网络接收 {:.2} MiB",
            delta,speed,metrics.active.load(Ordering::Relaxed),workers,bytes as f64/1_048_576.0);
        previous=bytes;at=now;
    }
}
struct Active<'a>(&'a Metrics);
impl<'a> Active<'a>{fn new(m:&'a Metrics)->Self{let n=m.active.fetch_add(1,Ordering::SeqCst)+1;m.peak.fetch_max(n,Ordering::SeqCst);m.requests.fetch_add(1,Ordering::Relaxed);Self(m)}}
impl Drop for Active<'_>{fn drop(&mut self){self.0.active.fetch_sub(1,Ordering::SeqCst);}}
fn fetch(client:&Client,m:&Media,folder:&PathBuf,max:u64,stop:&AtomicBool,metrics:&Metrics,buf:&mut [u8])->Result<Downloaded>{
    let url=media_url(m.url.as_deref().ok_or_else(||anyhow!("无媒体直链"))?,m.kind).ok_or_else(||anyhow!("媒体地址无效"))?;
    if stop.load(Ordering::Relaxed){bail!("用户停止")}
    let _active=Active::new(metrics);
    // The CDN client has no Cookie, authorization or X request headers, and does not follow redirects.
    let mut response=client.get(url).send().map_err(|_|anyhow!("媒体网络请求失败"))?;
    let status=response.status().as_u16();
    if status!=200{bail!("HTTP {status}")}
    let expected=response.content_length();
    if expected.map(|n|n>max).unwrap_or(false){bail!("超过单文件大小限制")}
    let mut temp=tempfile::Builder::new().prefix(".xrust-").suffix(".part").tempfile_in(folder)?;
    let mut hasher=Sha256::new();let mut size=0u64;let mut head=Vec::with_capacity(64);
    {
        let mut writer=BufWriter::with_capacity(512*1024,temp.as_file_mut());
        loop{
            if stop.load(Ordering::Relaxed){bail!("用户停止")}
            let n=response.read(buf).map_err(|_|anyhow!("下载中断"))?;
            if n==0{break}
            metrics.wire_bytes.fetch_add(n as u64,Ordering::Relaxed);
            size+=n as u64;if size>max{bail!("超过单文件大小限制")}
            if head.len()<64{head.extend_from_slice(&buf[..n.min(64-head.len())]);}
            writer.write_all(&buf[..n])?;hasher.update(&buf[..n]);
        }
        writer.flush()?;
    }
    if size==0||expected.map(|n|n!=size).unwrap_or(false){bail!("返回为空或长度不完整")}
    let extension=signature(&head,m.kind).ok_or_else(||anyhow!("文件格式校验失败"))?.to_string();
    // Keep V0.3 durability: flush and sync before atomic placement.
    temp.as_file().sync_all()?;
    metrics.bytes.fetch_add(size,Ordering::Relaxed);
    Ok(Downloaded{temp,size,digest:format!("{:x}",hasher.finalize()),extension})
}
pub fn worker(rx:crossbeam_channel::Receiver<Job>,client:Client,max:u64,attempts:usize,stop:Arc<AtomicBool>,halt:Arc<AtomicBool>,metrics:Arc<Metrics>){
    // Reuse one read buffer for the lifetime of this worker.
    let mut buf=vec![0u8;256*1024];
    for job in rx.iter(){
        let mut answer=Err(anyhow!("任务停止，或媒体服务已限制访问"));
        for attempt in 0..attempts {
            if stop.load(Ordering::Relaxed)||halt.load(Ordering::Relaxed){break}
            answer=fetch(&client,&job.media,&job.folder,max,&stop,&metrics,&mut buf);
            match &answer{
                Ok(_)=>break,
                Err(e) if e.to_string()=="HTTP 429"=>{
                    if !halt.swap(true,Ordering::SeqCst){
                        eprintln!("[限流] 媒体服务返回 HTTP 429：停止新增下载请求，请稍后再运行。");
                    }
                    break
                }
                Err(e) if matches!(e.to_string().as_str(),"HTTP 401"|"HTTP 403"|"HTTP 404")=>break,
                _=>if attempt+1<attempts{std::thread::sleep(Duration::from_millis(600*(attempt+1) as u64));},
            }
        }
        let _=job.result.send((job.media,answer));
    }
}
pub fn place(mut data:Downloaded,folder:&std::path::Path,stem:&str)->Result<crate::storage::Local>{
    for i in 1..10000{
        let name=format!("{}{}.{ext}",stem,if i==1{String::new()}else{format!("_{i}")},ext=data.extension);
        let dest=folder.join(&name);
        match data.temp.persist_noclobber(dest){
            Ok(_)=>return Ok(crate::storage::Local{name,size:data.size,digest:data.digest}),
            Err(e) if e.error.kind()==std::io::ErrorKind::AlreadyExists=>{data.temp=e.file;},
            Err(e)=>return Err(anyhow!("文件保存失败：{}",e.error)),
        }
    }
    bail!("文件名冲突过多")
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn rolling_window_refills_without_batch_barrier(){
        let mut w=Window::new(5,2);
        assert_eq!(w.next_slot(),Some(0));
        assert_eq!(w.next_slot(),Some(1));
        assert_eq!(w.next_slot(),None);
        w.finish();
        assert_eq!(w.inflight(),1);
        assert_eq!(w.next_slot(),Some(2)); // another older job remains outstanding
        w.finish();assert_eq!(w.next_slot(),Some(3));
        w.finish();assert_eq!(w.next_slot(),Some(4));
        w.finish();assert_eq!(w.next_slot(),None);
        w.finish();assert_eq!(w.completed(),5);assert_eq!(w.inflight(),0);
    }
    #[test]
    fn window_zero_tasks_and_cancel_with_pending(){
        let mut empty=Window::new(0,8);assert_eq!(empty.next_slot(),None);
        let mut w=Window::new(10,2);
        assert_eq!(w.next_slot(),Some(0));assert_eq!(w.next_slot(),Some(1));
        // Stop submitting, but drain in-flight results.
        w.finish();w.finish();
        assert_eq!(w.inflight(),0);assert_eq!(w.completed(),2);
    }
}
