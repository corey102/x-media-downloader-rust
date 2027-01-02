// Finite pagination: progress is measured by unique media keys, NOT opaque cursor strings.
use std::collections::{HashMap,HashSet};
use crate::api::{Kind,Media,Page};

#[derive(Default)]
pub struct Inventory {
    seen_posts: HashSet<String>,
    seen_media_posts: HashSet<String>,
    seen_media: HashMap<String,usize>,
    pub items: Vec<Media>,
    pub images: usize,
    pub videos: usize,
}
impl Inventory {
    pub fn add(&mut self, page: Page) -> (usize,usize) {
        self.seen_posts.extend(page.post_ids);
        self.seen_media_posts.extend(page.media_post_ids);
        let mut images=0;
        let mut videos=0;
        for m in page.items {
            let key=m.key();
            if let Some(&i)=self.seen_media.get(&key){
                if self.items[i].url.is_none()&&m.url.is_some(){self.items[i]=m;}
            }else{
                self.seen_media.insert(key,self.items.len());
                match m.kind {
                    Kind::Image=>images+=1,
                    Kind::Video=>videos+=1,
                }
                self.items.push(m);
            }
        }
        self.images+=images;
        self.videos+=videos;
        (images,videos)
    }
    // Merge reply results into the existing post/position index. If both sources
    // identify an occupied position with different known assets, retain the old
    // mapping and flag the conflict instead of incorrectly skipping/renaming it.
    pub fn merge_replies(&mut self, mut page:Page)->(usize,usize,usize) {
        let known:HashMap<(String,String),usize>=self.items.iter()
            .filter(|m|m.url.is_some()).map(|m|((m.id.clone(),m.asset.clone()),m.pos)).collect();
        let mut conflicts=0;
        page.items.retain(|m|{
            if let Some(&i)=self.seen_media.get(&m.key()) {
                let old=&self.items[i];
                if old.kind!=m.kind || (old.url.is_some()&&m.url.is_some()&&old.asset!=m.asset) {
                    conflicts+=1;return false;
                }
            }
            if m.url.is_some() && known.get(&(m.id.clone(),m.asset.clone())).map(|&p|p!=m.pos).unwrap_or(false) {
                conflicts+=1;return false;
            }
            true
        });
        let (images,videos)=self.add(page);
        (images,videos,conflicts)
    }
    pub fn into_page(self)->Page{
        Page{items:self.items,post_ids:self.seen_posts,media_post_ids:self.seen_media_posts,..Page::default()}
    }
    pub fn posts(&self)->usize {self.seen_posts.len()}
    pub fn media_posts(&self)->usize {self.seen_media_posts.len()}
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Continue,
    Terminal,
    RepeatedCursor,
    NoProgress,
    PageLimit,
}
pub struct Pagination {
    seen_cursors: HashSet<String>,
    pub pages: usize,
    pub stagnant: usize,
    limit: usize,
    stale_limit: usize,
}
impl Pagination {
    pub fn new(limit: usize, stale_limit: usize) -> Self {
        Self {
            seen_cursors: HashSet::new(),
            pages: 0,
            stagnant: 0,
            limit: limit.max(1),
            stale_limit: stale_limit.max(1),
        }
    }
    pub fn observe(&mut self, new_media: usize, terminal: bool, next: Option<&str>) -> End {
        self.pages += 1;
        if new_media > 0 { self.stagnant = 0; } else { self.stagnant += 1; }
        if terminal || next.is_none() { return End::Terminal; }
        if !self.seen_cursors.insert(next.unwrap().to_owned()) { return End::RepeatedCursor; }
        if self.stagnant >= self.stale_limit { return End::NoProgress; }
        if self.pages >= self.limit { return End::PageLimit; }
        End::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample_page(cursor:&str)->Page {
        let mut page=Page{cursor:Some(cursor.into()),..Page::default()};
        for i in 0..22 {
            let id=format!("{}",1800000000000000000u64+i);
            page.post_ids.insert(id.clone());
            page.media_post_ids.insert(id.clone());
            let kind=if i<18{Kind::Image}else{Kind::Video};
            page.items.push(Media{id,pos:1,date:"261226".into(),kind,url:None,asset:format!("asset_{i}")});
        }
        page
    }
    #[test]
    fn real_inventory_deduplicates_repeat_pages_and_preserves_18_4() {
        let mut p=Pagination::new(500,3);
        let mut inv=Inventory::default();
        for i in 1..=4 {
            let cursor=format!("cursor_{i}");
            let (a,b)=inv.add(sample_page(&cursor));
            let decision=p.observe(a+b,false,Some(&cursor));
            assert_eq!(decision,if i==4{End::NoProgress}else{End::Continue});
        }
        assert_eq!((inv.images,inv.videos,inv.items.len()),(18,4,22));
        assert_eq!((inv.posts(),inv.media_posts()),(22,22));
        assert_eq!(p.pages,4);
    }
    #[test]
    fn screenshot_regression_changing_cursors_no_new_media() {
        let mut p=Pagination::new(500,3);
        assert_eq!(p.observe(22,false,Some("cursor_1")),End::Continue);
        assert_eq!(p.observe(0,false,Some("cursor_2")),End::Continue);
        assert_eq!(p.observe(0,false,Some("cursor_3")),End::Continue);
        assert_eq!(p.observe(0,false,Some("cursor_4")),End::NoProgress);
        assert_eq!(p.pages,4);
    }
    #[test]
    fn intermittent_empty_pages_do_not_stop_early() {
        let mut p=Pagination::new(500,3);
        assert_eq!(p.observe(22,false,Some("a")),End::Continue);
        assert_eq!(p.observe(0,false,Some("b")),End::Continue);
        assert_eq!(p.observe(0,false,Some("c")),End::Continue);
        assert_eq!(p.observe(4,false,Some("d")),End::Continue);
        assert_eq!(p.stagnant,0);
        assert_eq!(p.observe(0,true,None),End::Terminal);
    }
    #[test]
    fn repeat_cursor_stops_and_hard_limit_stops() {
        let mut p=Pagination::new(500,3);
        assert_eq!(p.observe(22,false,Some("same")),End::Continue);
        assert_eq!(p.observe(0,false,Some("same")),End::RepeatedCursor);
        let mut p=Pagination::new(2,3);
        assert_eq!(p.observe(10,false,Some("a")),End::Continue);
        assert_eq!(p.observe(10,false,Some("b")),End::PageLimit);
    }
    #[test]
    fn zero_media_empty_cursor_ends() {
        let mut p=Pagination::new(500,3);
        assert_eq!(p.observe(0,false,None),End::Terminal);
    }
    #[test]
    fn reply_merge_flags_conflicting_asset_at_existing_position(){
        let mut first=sample_page("old");
        let mut second=sample_page("new");
        first.items[0].url=Some("https://pbs.twimg.com/media/old.jpg".into());
        second.items[0].url=Some("https://pbs.twimg.com/media/new.jpg".into());
        second.items[0].asset="different".into();
        let mut inv=Inventory::default();
        inv.add(first);
        assert_eq!(inv.merge_replies(second),(0,0,1));
        assert_eq!(inv.items[0].asset,"asset_0");
    }
    #[test]
    fn merged_detail_and_account_media_do_not_double_count_and_can_fill_missing_url(){
        let first=sample_page("one");
        let mut second=sample_page("two");
        second.items[0].url=Some("https://pbs.twimg.com/media/fixture.jpg?name=orig".into());
        let mut inv=Inventory::default();
        assert_eq!(inv.add(first),(18,4));
        assert_eq!(inv.add(second),(0,0));
        assert_eq!(inv.items.len(),22);
        assert!(inv.items[0].url.is_some());
        assert_eq!(inv.into_page().items.len(),22);
    }

}
