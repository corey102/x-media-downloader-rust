// Supplemental scan through the documented X API, using a separate authorized
// API token. Session cookies and token are never forwarded to media CDNs.
use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, FixedOffset};
use reqwest::blocking::Client;
use serde_json::Value;
use std::{collections::{HashMap, HashSet}, sync::atomic::{AtomicBool, Ordering}};
use crate::api::{asset_key, media_url, Kind, Media, Page, Profile};
use crate::scan::End;

pub struct RepliesApi {
    client: Client,
    token: String,
    halted: AtomicBool,
}
impl RepliesApi {
    pub fn new(client: Client, token: String) -> Self {
        Self {client, token, halted: AtomicBool::new(false)}
    }

    pub fn page(&self, profile: &Profile, cursor: Option<&str>) -> Result<Page> {
        if self.halted.load(Ordering::Relaxed) { bail!("回复接口已停止请求"); }
        if !valid_id(&profile.id) { bail!("账号数字 ID 无效"); }
        let endpoint = format!("https://api.x.com/2/users/{}/tweets", profile.id);
        let mut req = self.client.get(endpoint).bearer_auth(&self.token).query(&[
            ("max_results", "100"),
            ("exclude", "retweets"),
            ("post.fields", "author_id,attachments,created_at,in_reply_to_user_id,referenced_posts"),
            ("expansions", "attachments.media_keys"),
            ("media.fields", "media_key,type,url,variants"),
        ]);
        if let Some(token) = cursor { req = req.query(&[("pagination_token", token)]); }
        let response = req.send().map_err(|_| anyhow!("回复接口网络失败或超时"))?;
        let status = response.status().as_u16();
        if matches!(status, 401 | 403 | 429) {
            self.halted.store(true, Ordering::Relaxed);
            bail!("回复接口 HTTP {status}：授权不足或访问受限；停止新增补扫请求");
        }
        if status != 200 { bail!("回复接口 HTTP {status}"); }
        let value: Value = response.json().map_err(|_| anyhow!("回复接口返回非 JSON"))?;
        parse_page(&value, profile)
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 25 && id.bytes().all(|b| b.is_ascii_digit())
}
fn refs(post: &Value) -> impl Iterator<Item = &Value> {
    post.get("referenced_posts").or_else(|| post.get("referenced_tweets"))
        .and_then(Value::as_array).into_iter().flatten()
}
fn is_reply(post: &Value) -> bool {
    post.get("in_reply_to_user_id").and_then(Value::as_str).is_some()
        || refs(post).any(|r| r.get("type").and_then(Value::as_str) == Some("replied_to"))
}
fn is_repost(post: &Value) -> bool {
    refs(post).any(|r| matches!(r.get("type").and_then(Value::as_str), Some("retweeted" | "reposted")))
}
fn post_date(post: &Value) -> Option<String> {
    let d = DateTime::parse_from_rfc3339(post.get("created_at")?.as_str()?).ok()?;
    Some(d.with_timezone(&FixedOffset::east_opt(8 * 3600)?).format("%y%m%d").to_string())
}
fn parse_page(value: &Value, profile: &Profile) -> Result<Page> {
    if value.get("errors").map(|v| !v.as_array().map(|a| a.is_empty()).unwrap_or(false)).unwrap_or(false) {
        bail!("回复接口返回错误或部分数据；补扫完整性未确认");
    }
    let meta = value.get("meta").and_then(Value::as_object).context("回复接口缺少分页信息")?;
    let result_count = meta.get("result_count").and_then(Value::as_u64).context("回复接口缺少结果数")?;
    let cursor = match meta.get("next_token") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => bail!("回复接口分页游标无效"),
    };
    let empty = Vec::new();
    let data = match value.get("data") {
        Some(v) => v.as_array().context("回复接口推文列表无效")?,
        None if result_count == 0 => &empty,
        None => bail!("回复接口推文列表缺失"),
    };
    if data.len() as u64 != result_count { bail!("回复接口结果数不一致"); }
    let mut page = Page { terminal: cursor.is_none(), cursor, ..Page::default() };
    let mut media_by_key = HashMap::new();
    if let Some(media) = value.pointer("/includes/media") {
        let list = media.as_array().context("回复接口媒体列表无效")?;
        for m in list {
            if let Some(k) = m.get("media_key").and_then(Value::as_str) {
                media_by_key.insert(k, m);
            } else { page.parse_errors += 1; }
        }
    }
    for post in data {
        let Some(id) = post.get("id").and_then(Value::as_str).filter(|id| valid_id(id)) else {
            page.parse_errors += 1; continue;
        };
        // Never traverse another user's conversation, quote, or referenced post.
        match post.get("author_id").and_then(Value::as_str) {
            Some(author) if author == profile.id.as_str() => {},
            _ => { page.parse_errors += 1; continue; }
        }
        if is_repost(post) { continue; }
        if !page.post_ids.insert(id.to_owned()) { continue; }
        if !is_reply(post) { continue; }
        let Some(keys) = post.pointer("/attachments/media_keys") else { continue; };
        let Some(keys) = keys.as_array() else { page.parse_errors += 1; continue; };
        // Media explicitly sourced from a different post are not owned attachments.
        if let Some(source) = post.pointer("/attachments/media_source_tweet_id")
            .or_else(|| post.pointer("/attachments/media_source_post_id")) {
            let own = match source {
                Value::String(s) => s == id,
                Value::Array(a) => !a.is_empty() && a.iter().all(|s| s.as_str() == Some(id)),
                _ => false,
            };
            if !own { page.parse_errors += 1; continue; }
        }
        if keys.is_empty() { continue; }
        page.media_post_ids.insert(id.to_owned());
        let Some(date) = post_date(post) else { page.parse_errors += 1; continue; };
        for (i, key) in keys.iter().enumerate() {
            let Some(key) = key.as_str() else { page.parse_errors += 1; continue; };
            let Some(m) = media_by_key.get(key) else { page.parse_errors += 1; continue; };
            let kind = match m.get("type").and_then(Value::as_str) {
                Some("photo") => Kind::Image,
                Some("video" | "animated_gif") => Kind::Video,
                _ => { page.parse_errors += 1; continue; }
            };
            let url = match kind {
                Kind::Image => m.get("url").and_then(Value::as_str)
                    .and_then(|u| media_url(u, kind)).map(|u| u.to_string()),
                Kind::Video => m.get("variants").and_then(Value::as_array).and_then(|variants| {
                    variants.iter().filter_map(|v| {
                        let url = media_url(v.get("url")?.as_str()?, kind)?;
                        let bitrate = v.get("bit_rate").or_else(|| v.get("bitrate"))
                            .and_then(Value::as_u64).unwrap_or(0);
                        Some((bitrate, url))
                    }).max_by_key(|(rate, _)| *rate).map(|(_, u)| u.to_string())
                })
            };
            let pos = i + 1;
            if pos > 99 { page.parse_errors += 1; continue; }
            let asset = url.as_deref().and_then(|u| asset_key(u, kind))
                .unwrap_or_else(|| format!("post:{id}_{pos:02}"));
            page.items.push(Media { id: id.to_owned(), pos, date: date.clone(), kind, url, asset });
        }
    }
    Ok(page)
}

// Text-only or even empty pages may legitimately have a next token.
// Terminate only on a real end, repeated cursor, or separately bounded page cap.
pub struct ReplyPagination {
    seen: HashSet<String>,
    pub pages: usize,
    limit: usize,
}
impl ReplyPagination {
    pub fn new(limit: usize) -> Self {
        Self { seen: HashSet::new(), pages: 0, limit: limit.max(1) }
    }
    pub fn observe(&mut self, terminal: bool, next: Option<&str>) -> End {
        self.pages += 1;
        if terminal || next.is_none() { return End::Terminal; }
        if !self.seen.insert(next.unwrap().to_owned()) { return End::RepeatedCursor; }
        if self.pages >= self.limit { return End::PageLimit; }
        End::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use crate::scan::Inventory;
    fn profile() -> Profile {
        Profile { id: "42".into(), handle: "example".into(), name: "Example".into(), statuses_count: None }
    }
    fn fixture() -> Value {
        json!({
          "data": [
            {"id":"100","author_id":"42","created_at":"2026-12-29T18:00:00Z","referenced_posts":[{"type":"replied_to","id":"90"}],"attachments":{"media_keys":["3_a","7_b"]}},
            {"id":"101","author_id":"42","created_at":"2026-12-29T18:00:00Z","attachments":{"media_keys":["3_a"]}},
            {"id":"102","author_id":"42","in_reply_to_user_id":"7","created_at":"2026-12-29T18:00:00Z"},
            {"id":"103","author_id":"42","referenced_posts":[{"type":"retweeted","id":"100"}],"attachments":{"media_keys":["3_a"]}}
          ],
          "includes":{"media":[
            {"media_key":"3_a","type":"photo","url":"https://pbs.twimg.com/media/fixture.jpg?name=small"},
            {"media_key":"7_b","type":"video","variants":[
              {"url":"https://video.twimg.com/ext_tw_video/23/pu/vid/low.mp4","bit_rate":256000},
              {"url":"https://video.twimg.com/ext_tw_video/23/pu/vid/high.mp4","bit_rate":2048000}
            ]}
          ],"posts":[{"id":"90","author_id":"7","attachments":{"media_keys":["3_a"]}}]},
          "meta":{"result_count":4,"next_token":"next"}
        })
    }
    #[test]
    fn only_authored_direct_reply_images_and_best_video() {
        let page = parse_page(&fixture(), &profile()).unwrap();
        assert_eq!(page.post_ids.len(), 3);
        assert_eq!(page.media_post_ids.len(), 1);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].date, "261230");
        assert!(page.items[0].url.as_ref().unwrap().contains("name=orig"));
        assert!(page.items[1].url.as_ref().unwrap().ends_with("high.mp4"));
        assert_eq!(page.parse_errors, 0);
        assert!(!page.terminal);
        let mut inv = Inventory::default();
        assert_eq!(inv.add(page), (1, 1));
        assert_eq!(inv.add(parse_page(&fixture(), &profile()).unwrap()), (0, 0));
    }
    #[test]
    fn wrong_author_and_missing_expansion_do_not_mark_clean() {
        let mut v = fixture();
        v["data"][0]["author_id"] = json!("66");
        let p = parse_page(&v, &profile()).unwrap();
        assert!(p.items.is_empty()); assert_eq!(p.parse_errors, 1);
        let mut v = fixture();
        v["includes"]["media"] = json!([]);
        let p = parse_page(&v, &profile()).unwrap();
        assert_eq!(p.parse_errors, 2); assert!(p.items.is_empty());
    }
    #[test]
    fn skips_media_explicitly_sourced_from_other_post() {
        let mut v = fixture();
        v["data"][0]["attachments"]["media_source_tweet_id"] = json!(["90"]);
        let p = parse_page(&v, &profile()).unwrap();
        assert!(p.items.is_empty());
        assert!(p.parse_errors > 0);
    }
    #[test]
    fn long_text_only_and_empty_pages_do_not_stop_pagination() {
        let mut state = ReplyPagination::new(10);
        for i in 0..5 {
            let token = format!("t{i}");
            let p = parse_page(&json!({"meta":{"result_count":0,"next_token":token}}), &profile()).unwrap();
            assert!(!p.terminal);
            assert_eq!(state.observe(p.terminal, p.cursor.as_deref()), End::Continue);
        }
        assert_eq!(state.observe(true, None), End::Terminal);
    }
    #[test]
    fn repeated_tokens_and_limit_are_incomplete() {
        let mut state = ReplyPagination::new(3);
        assert_eq!(state.observe(false, Some("a")), End::Continue);
        assert_eq!(state.observe(false, Some("a")), End::RepeatedCursor);
        let mut state = ReplyPagination::new(2);
        assert_eq!(state.observe(false, Some("a")), End::Continue);
        assert_eq!(state.observe(false, Some("b")), End::PageLimit);
    }
    #[test]
    fn malformed_partial_or_missing_pagination_not_a_terminal() {
        for v in [json!({}),json!({"meta":{"result_count":1}}),json!({"errors":[{"title":"limited"}],"meta":{"result_count":0}})] {
            assert!(parse_page(&v, &profile()).is_err());
        }
        assert!(parse_page(&json!({"meta":{"result_count":0}}), &profile()).unwrap().terminal);
    }
}
