//! Host side of the extension API: executes `wave.*` calls made by extension code.
use crate::store::{now, Bookmark, Store};
use serde_json::{json, Value};

const STORAGE_QUOTA: usize = 256 * 1024;

/// The tab an API call came from.
pub struct Ctx {
    pub url: String,
    pub title: String,
}

/// Result of a call, plus an optional URL the browser should open in a new tab.
pub struct Outcome {
    pub result: Result<Value, String>,
    pub open_tab: Option<String>,
}

fn err(m: impl Into<String>) -> Outcome {
    Outcome { result: Err(m.into()), open_tab: None }
}
fn ok(v: Value) -> Outcome {
    Outcome { result: Ok(v), open_tab: None }
}

pub fn call(st: &mut Store, ext_id: &str, method: &str, args: &Value, ctx: &Ctx) -> Outcome {
    let perms = match st.extensions.iter().find(|e| e.id == ext_id && e.enabled) {
        Some(e) => e.permissions.clone(),
        None => return err("This extension is not enabled."),
    };
    let ns = method.split('.').next().unwrap_or("");
    if !["storage", "tabs", "bookmarks", "history"].contains(&ns) {
        return err(format!("Unknown API method: {method}"));
    }
    if !perms.iter().any(|p| p == ns) {
        return err(format!("This extension does not have the \"{ns}\" permission."));
    }
    let a = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);

    match method {
        "storage.get" => {
            let v = st.ext_storage.get(ext_id).and_then(|m| m.get(a(0).as_str().unwrap_or(""))).cloned();
            ok(v.unwrap_or(Value::Null))
        }
        "storage.set" => {
            let Some(k) = a(0).as_str().map(String::from) else { return err("Storage keys must be strings.") };
            let entry = st.ext_storage.entry(ext_id.to_string()).or_insert_with(|| json!({}));
            let mut next = entry.clone();
            next[&k] = a(1);
            if next.to_string().len() > STORAGE_QUOTA {
                return err("Storage quota exceeded (256 KB per extension).");
            }
            *entry = next;
            st.save_ext_storage();
            ok(json!(true))
        }
        "storage.remove" => {
            if let Some(m) = st.ext_storage.get_mut(ext_id).and_then(|v| v.as_object_mut()) {
                m.remove(a(0).as_str().unwrap_or(""));
            }
            st.save_ext_storage();
            ok(json!(true))
        }
        "storage.clear" => {
            st.ext_storage.remove(ext_id);
            st.save_ext_storage();
            ok(json!(true))
        }
        "tabs.open" => {
            let u = a(0).as_str().unwrap_or("").to_string();
            if u.starts_with("http://") || u.starts_with("https://") {
                Outcome { result: Ok(json!(true)), open_tab: Some(u) }
            } else {
                err("tabs.open only accepts http:// and https:// URLs.")
            }
        }
        "tabs.current" => ok(json!({"url": ctx.url, "title": ctx.title})),
        "bookmarks.add" => {
            let o = a(0);
            let url = o["url"].as_str().filter(|u| !u.is_empty()).unwrap_or(&ctx.url).to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return err("Only http(s) pages can be bookmarked.");
            }
            if st.is_bookmarked(&url) {
                return ok(json!(false));
            }
            let title = o["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(if ctx.title.is_empty() { &url } else { &ctx.title }).to_string();
            st.bookmarks.push(Bookmark { url, title, ts: now() });
            st.save_bookmarks();
            ok(json!(true))
        }
        "bookmarks.list" => ok(json!(st.bookmarks.iter().rev().map(|b| json!({"url": b.url, "title": b.title})).collect::<Vec<_>>())),
        "history.search" => {
            let q = a(0).as_str().unwrap_or("").to_lowercase();
            let limit = a(1).as_u64().unwrap_or(20).clamp(1, 100) as usize;
            let hits: Vec<Value> = st
                .history
                .iter()
                .rev()
                .filter(|h| q.is_empty() || format!("{} {}", h.title, h.url).to_lowercase().contains(&q))
                .take(limit)
                .map(|h| json!({"url": h.url, "title": h.title, "ts": h.ts}))
                .collect();
            ok(json!(hits))
        }
        _ => err(format!("Unknown API method: {method}")),
    }
}
