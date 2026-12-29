use crate::api::{asset_key, Kind, Media};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest,Sha256};
use std::{collections::HashMap, fs::{self,File},io::Read,path::{Path,PathBuf},time::SystemTime};

pub fn safe_name(value:&str)->String{
    let s:String=value.chars().filter(|c|!c.is_control()).map(|c|if "\\/:*?\"<>|".contains(c){'_'}else{c}).collect();
    let mut out=String::new();let mut units=0;
    for c in s.trim().chars(){if units+c.len_utf16()>100{break};units+=c.len_utf16();out.push(c);}
    out.trim_end_matches(|c|c=='.'||c==' ').to_string()
}
pub fn account_folder(root:&Path,label:&str,handle:&str)->Result<PathBuf>{
    let label=safe_name(label);
    let expected=format!("{label}@{handle}");
    let mut candidates=Vec::new();
    for entry in fs::read_dir(root)? {
        let entry=entry?;let path=entry.path();let ft=entry.file_type()?;
        if !ft.is_dir()||ft.is_symlink(){continue}
        let name=entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case(&expected){return Ok(path)}
        if name.to_ascii_lowercase().ends_with(&format!("@{}",handle.to_ascii_lowercase())){candidates.push(path)}
    }
    match candidates.len(){
        0=>{if label.is_empty(){bail!("无法识别显示名，且未提供自定义名前缀");}let p=root.join(expected);fs::create_dir(&p).with_context(||format!("创建文件夹 {}",p.display()))?;Ok(p)}
        1=>{println!("@{handle} 复用已有目录：{}",candidates[0].display());Ok(candidates.remove(0))}
        _=>bail!("存在多个同 Handle 文件夹，且没有精确匹配；请先手动整理"),
    }
}
pub fn signature(bytes:&[u8],kind:Kind)->Option<&'static str>{
    if kind==Kind::Video{return (bytes.get(4..8)==Some(&b"ftyp"[..])&&!bytes.windows(4).any(|x|x==b"avif"||x==b"avis")).then_some("mp4")}
    if bytes.starts_with(b"\xff\xd8\xff"){return Some("jpg")}
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n"){return Some("png")}
    if bytes.starts_with(b"GIF87a")||bytes.starts_with(b"GIF89a"){return Some("gif")}
    if bytes.starts_with(b"RIFF")&&bytes.get(8..12)==Some(&b"WEBP"[..]){return Some("webp")}
    if bytes.get(4..8)==Some(&b"ftyp"[..])&&bytes.windows(4).any(|x|x==b"avif"||x==b"avis"){return Some("avif")}
    None
}
fn local_kind(path:&Path)->Option<Kind>{
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str(){
        "jpg"|"jpeg"|"png"|"gif"|"webp"|"avif"=>Some(Kind::Image),
        "mp4"|"mov"|"m4v"=>Some(Kind::Video),
        _=>None
    }
}
fn valid_local(path:&Path,expected:u64)->bool{
    let Ok(meta)=fs::symlink_metadata(path) else{return false};
    if !meta.is_file()||meta.file_type().is_symlink()||meta.len()==0||meta.len()!=expected{return false}
    let Some(kind)=local_kind(path) else{return false};
    let Ok(mut f)=File::open(path) else{return false};let mut b=[0u8;64];
    match f.read(&mut b){Ok(n)=>signature(&b[..n],kind).is_some(),Err(_)=>false}
}
pub fn sha_file(path:&Path)->Result<String>{
    let mut f=File::open(path)?;let mut h=Sha256::new();let mut b=vec![0;1024*1024];
    loop{let n=f.read(&mut b)?;if n==0{break}h.update(&b[..n]);}
    Ok(format!("{:x}",h.finalize()))
}
/// One mutually exclusive reason per skipped unique media reference.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SkipReason {
    PostIndex,
    AssetIndex,
    Filename,
    Sha256,
    BatchAlias,
}
impl SkipReason {
    pub const ALL:[Self;5]=[Self::PostIndex,Self::AssetIndex,Self::Filename,Self::Sha256,Self::BatchAlias];
    pub fn code(self)->&'static str {
        match self {
            Self::PostIndex=>"post_index",
            Self::AssetIndex=>"asset_index",
            Self::Filename=>"filename_match",
            Self::Sha256=>"sha256_match",
            Self::BatchAlias=>"batch_alias",
        }
    }
    pub fn label(self)->&'static str {
        match self {
            Self::PostIndex=>"推文ID及媒体序号已存在",
            Self::AssetIndex=>"媒体唯一标识已存在",
            Self::Filename=>"本地文件名匹配推文及媒体序号",
            Self::Sha256=>"SHA-256内容完全相同",
            Self::BatchAlias=>"同批次媒体标识重复",
        }
    }
}
#[derive(Clone,Debug)]
pub struct Local {pub name:String,pub size:u64,pub digest:String}
pub struct Index{
    pub folder:PathBuf,
    db:Connection,
    by_size:HashMap<u64,Vec<PathBuf>>,
    by_key:HashMap<String,Local>,
    digest_cache:HashMap<PathBuf,(SystemTime,String)>,
}
impl Index{
    pub fn open(folder:PathBuf)->Result<Self>{
        let db=Connection::open(folder.join(".xmedia_index.sqlite3"))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;
            CREATE TABLE IF NOT EXISTS posts(k TEXT PRIMARY KEY,asset TEXT NOT NULL,name TEXT NOT NULL,size INTEGER NOT NULL,digest TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS assets(k TEXT PRIMARY KEY,name TEXT NOT NULL,size INTEGER NOT NULL,digest TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY,value TEXT NOT NULL);")?;
        let mut this=Self{folder,db,by_size:HashMap::new(),by_key:HashMap::new(),digest_cache:HashMap::new()};
        let regex=regex::Regex::new(r"_\d{6}_(\d{5,25}_\d{2})(?:_\d+)?\.[^.]+$")?;
        for e in fs::read_dir(&this.folder)?{
            let e=e?;let p=e.path();
            if local_kind(&p).is_none()||!e.file_type()?.is_file(){continue}
            let size=e.metadata()?.len();if size==0{continue}
            this.by_size.entry(size).or_default().push(p.clone());
            let name=e.file_name().to_string_lossy().into_owned();
            if let Some(c)=regex.captures(&name){
                if valid_local(&p,size){this.by_key.insert(c[1].to_string(),Local{name:name.clone(),size,digest:String::new()});}
            }
        }
        this.import_csv()?;
        Ok(this)
    }
    fn path(&self,name:&str)->Option<PathBuf>{
        if name.is_empty()||name.contains('/')||name.contains('\\')||name.contains(':')||name=="."||name==".."{return None}
        Some(self.folder.join(name))
    }
    fn verified(&self,l:Local)->Option<Local>{
        self.path(&l.name).filter(|p|valid_local(p,l.size)).map(|_|l)
    }
    pub fn lookup_with_reason(&self,m:&Media)->Result<Option<(Local,SkipReason)>>{
        let key=m.key();
        let a:Option<Local>=self.db.query_row("SELECT name,size,digest FROM posts WHERE k=?",params![key],|r|Ok(Local{name:r.get(0)?,size:r.get(1)?,digest:r.get(2)?})).optional()?;
        if let Some(l)=a.and_then(|l|self.verified(l)){return Ok(Some((l,SkipReason::PostIndex)))}
        let a:Option<Local>=self.db.query_row("SELECT name,size,digest FROM assets WHERE k=?",params![&m.asset],|r|Ok(Local{name:r.get(0)?,size:r.get(1)?,digest:r.get(2)?})).optional()?;
        if let Some(l)=a.and_then(|l|self.verified(l)){return Ok(Some((l,SkipReason::AssetIndex)))}
        Ok(self.by_key.get(&m.key()).cloned().and_then(|l|self.verified(l)).map(|l|(l,SkipReason::Filename)))
    }
    pub fn lookup(&self,m:&Media)->Result<Option<Local>>{
        Ok(self.lookup_with_reason(m)?.map(|(l,_)|l))
    }
    pub fn remember(&mut self,m:&Media,l:&Local)->Result<()>{
        if self.verified(l.clone()).is_none(){bail!("拒绝记录不存在或损坏的本地文件")}
        let tx=self.db.transaction()?;
        tx.execute("INSERT INTO posts(k,asset,name,size,digest) VALUES(?,?,?,?,?)
            ON CONFLICT(k) DO UPDATE SET asset=excluded.asset,name=excluded.name,size=excluded.size,digest=excluded.digest
            WHERE posts.asset<>excluded.asset OR posts.name<>excluded.name OR posts.size<>excluded.size OR posts.digest<>excluded.digest",
            params![m.key(),&m.asset,&l.name,l.size,&l.digest])?;
        tx.execute("INSERT INTO assets(k,name,size,digest) VALUES(?,?,?,?)
            ON CONFLICT(k) DO UPDATE SET name=excluded.name,size=excluded.size,digest=excluded.digest
            WHERE assets.name<>excluded.name OR assets.size<>excluded.size OR assets.digest<>excluded.digest",
            params![&m.asset,&l.name,l.size,&l.digest])?;
        tx.commit()?;
        if let Some(p)=self.path(&l.name){let values=self.by_size.entry(l.size).or_default();if !values.contains(&p){values.push(p)}}
        self.by_key.insert(m.key(),l.clone());Ok(())
    }
    // Only call for a newly written, already SHA-256-verified download.
    // Old index digests do not seed this cache.
    pub fn remember_downloaded(&mut self,m:&Media,l:&Local)->Result<()>{
        self.remember(m,l)?;
        if let Some(p)=self.path(&l.name){
            if let Ok(t)=fs::metadata(&p).and_then(|x|x.modified()){
                self.digest_cache.insert(p,(t,l.digest.clone()));
            }
        }
        Ok(())
    }
    pub fn same_content(&mut self,size:u64,digest:&str)->Result<Option<Local>>{
        for p in self.by_size.get(&size).cloned().unwrap_or_default(){
            if !valid_local(&p,size){continue}
            let before=fs::metadata(&p).and_then(|x|x.modified()).ok();
            let cached=self.digest_cache.get(&p).filter(|(t,_)|before.as_ref()==Some(t)).map(|(_,d)|d.clone());
            let d=if let Some(d)=cached{d}else{
                let d=sha_file(&p)?;
                let after=fs::metadata(&p).and_then(|x|x.modified()).ok();
                if before!=after||!valid_local(&p,size){continue}
                if let Some(t)=after {self.digest_cache.insert(p.clone(),(t,d.clone()));}
                d
            };
            if d==digest{return Ok(Some(Local{name:p.file_name().unwrap().to_string_lossy().into_owned(),size,digest:d}))}
        }
        Ok(None)
    }
    pub fn complete(&self)->Result<bool>{
        Ok(self.db.query_row("SELECT value FROM state WHERE k='baseline'",[],|r|r.get::<_,String>(0)).optional()?.as_deref()==Some("1"))
    }
    pub fn set_complete(&self,v:bool)->Result<()>{
        self.db.execute("INSERT OR REPLACE INTO state VALUES('baseline',?)",params![if v{"1"}else{"0"}])?;Ok(())
    }
    pub fn all_present(&self)->Result<bool>{
        let mut stmt=self.db.prepare("SELECT name,size,digest FROM assets UNION SELECT name,size,digest FROM posts")?;
        let mut rows=stmt.query([])?;
        while let Some(r)=rows.next()?{let l=Local{name:r.get(0)?,size:r.get(1)?,digest:r.get(2)?};if self.verified(l).is_none(){return Ok(false)}}
        Ok(true)
    }
    fn import_csv(&mut self)->Result<()>{
        let mut count=0;
        for e in fs::read_dir(&self.folder)?{
            let e=e?;let p=e.path();
            if p.extension().and_then(|x|x.to_str()).map(|x|x.eq_ignore_ascii_case("csv"))!=Some(true)||!e.file_type()?.is_file(){continue}
            let Ok(mut reader)=csv::ReaderBuilder::new().has_headers(false).flexible(true).from_path(&p) else{continue};
            let mut columns=None;
            for row in reader.records(){
                let Ok(row)=row else{continue};
                if columns.is_none(){
                    let u=row.iter().position(|s|s=="Media URL");
                    let n=row.iter().position(|s|s=="Saved Filename");
                    columns=u.zip(n);continue;
                }
                let (u,n)=columns.unwrap();
                let (Some(url),Some(name))=(row.get(u),row.get(n)) else{continue};
                let Some(path)=self.path(name) else{continue};
                let Some(kind)=local_kind(&path) else{continue};
                let Some(key)=asset_key(url,kind) else{continue};
                let Ok(meta)=fs::symlink_metadata(&path) else{continue};
                if !valid_local(&path,meta.len()){continue}
                let old:Option<Local>=self.db.query_row("SELECT name,size,digest FROM assets WHERE k=?",params![&key],|r|Ok(Local{name:r.get(0)?,size:r.get(1)?,digest:r.get(2)?})).optional()?;
                if old.and_then(|l|self.verified(l)).is_some(){continue}
                self.db.execute("INSERT OR REPLACE INTO assets VALUES(?,?,?,?)",params![key,name,meta.len(),""])?;
                count+=1;
            }
        }
        if count>0{println!("{}：迁移旧 CSV {count} 条",self.folder.display());}Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn folder_and_persistent_index(){
        let root=tempfile::tempdir().unwrap();
        let f=account_folder(root.path(),"猫咪大王","test").unwrap();
        assert_eq!(f.file_name().unwrap().to_str().unwrap(),"猫咪大王@test");
        let p=f.join("old.jpg");fs::write(&p,b"\xff\xd8\xfffixture\xff\xd9").unwrap();
        let size=fs::metadata(&p).unwrap().len();
        let m=Media{id:"1800000000000000001".into(),pos:1,date:"240601".into(),kind:Kind::Image,url:None,asset:"img:fixture".into()};
        let mut i=Index::open(f.clone()).unwrap();
        let digest=sha_file(&p).unwrap();let old=i.same_content(size,&digest).unwrap().unwrap();i.remember(&m,&old).unwrap();
        drop(i);let i=Index::open(f).unwrap();assert!(i.lookup(&m).unwrap().is_some());fs::remove_file(p).unwrap();assert!(i.lookup(&m).unwrap().is_none());
    }
    #[test]
    fn lookup_reasons_are_based_on_actual_matching_branch(){
        let root=tempfile::tempdir().unwrap();
        let f=root.path().to_path_buf();
        let mut m=Media{id:"1800000000000000001".into(),pos:1,date:"240601".into(),kind:Kind::Image,url:None,asset:"img:fixture".into()};
        let name=format!("Cat@test_240601_{}.jpg",m.key());
        let p=f.join(&name);
        fs::write(&p,b"\xff\xd8\xfffixture\xff\xd9").unwrap();
        let mut i=Index::open(f.clone()).unwrap();
        let (local,why)=i.lookup_with_reason(&m).unwrap().unwrap();
        assert_eq!(why,SkipReason::Filename);
        assert_eq!(local.name,name);
        i.remember(&m,&local).unwrap();
        assert_eq!(i.lookup_with_reason(&m).unwrap().unwrap().1,SkipReason::PostIndex);
        m.id="1800000000000000002".into();
        assert_eq!(i.lookup_with_reason(&m).unwrap().unwrap().1,SkipReason::AssetIndex);
        // A missing former file must not count as a skip from an index.
        fs::remove_file(&p).unwrap();
        assert!(i.lookup_with_reason(&m).unwrap().is_none());
    }

    #[test]
    fn verified_download_cache_and_unchanged_db_update(){
        let root=tempfile::tempdir().unwrap();
        let path=root.path().join("new.jpg");
        fs::write(&path,b"\xff\xd8\xfffixture\xff\xd9").unwrap();
        let local=Local{name:"new.jpg".into(),size:fs::metadata(&path).unwrap().len(),digest:sha_file(&path).unwrap()};
        let m=Media{id:"1800000000000000001".into(),pos:1,date:"240601".into(),kind:Kind::Image,url:None,asset:"img:fixture".into()};
        let mut index=Index::open(root.path().to_path_buf()).unwrap();
        index.remember_downloaded(&m,&local).unwrap();
        index.remember(&m,&local).unwrap();
        assert_eq!(index.same_content(local.size,&local.digest).unwrap().unwrap().name,local.name);
        assert_eq!(index.lookup_with_reason(&m).unwrap().unwrap().1,SkipReason::PostIndex);
    }

}
