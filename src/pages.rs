//! The locally hosted "wave.com" site. wry maps the `wave` custom protocol to
//! `http://wave.<host>/` on Windows, so `http://wave.com/...` is served from here, offline.
use crate::{import, passwd::Vault, store::{engine_url, now, Extension, Store}, Ev};
use serde_json::{json, Value};
use std::{borrow::Cow, sync::{Arc, Mutex}};
use tao::event_loop::EventLoopProxy;
use wry::http::{Request, Response};

const INDEX: &str = include_str!("../assets/site/index.html");
const CSS: &str = include_str!("../assets/site/site.css");
const JS: &str = include_str!("../assets/site/site.js");
const LOGO: &[u8] = include_bytes!("../assets/logo.png");
const LOGO_PRIVATE: &[u8] = include_bytes!("../assets/logo-purple.png");

fn reply(ct: &str, body: impl Into<Cow<'static, [u8]>>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .header("Content-Type", ct)
        .header("Cache-Control", "no-store")
        .body(body.into())
        .unwrap()
}

fn json_reply(v: Value) -> Response<Cow<'static, [u8]>> {
    reply("application/json", v.to_string().into_bytes())
}

pub fn handle(
    store: &Arc<Mutex<Store>>,
    proxy: &Mutex<EventLoopProxy<Ev>>,
    vault: &Option<Arc<Mutex<Vault>>>,
    req: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path().to_string();
    let body: Value = serde_json::from_slice(req.body()).unwrap_or(Value::Null);
    let s = |k: &str| body[k].as_str().unwrap_or("").to_string();

    if !path.starts_with("/api/") {
        return match path.as_str() {
            "/site.css" => reply("text/css; charset=utf-8", CSS.as_bytes()),
            "/site.js" => reply("text/javascript; charset=utf-8", JS.as_bytes()),
            "/logo.png" => reply("image/png", if store.lock().unwrap().private { LOGO_PRIVATE } else { LOGO }),
            _ => reply("text/html; charset=utf-8", INDEX.as_bytes()),
        };
    }

    // Only Wave's own pages (origin http://wave.com) may use the API. Without this, any website
    // could send requests to wave.com and, say, install an extension or clear your history.
    let same_origin = req.headers().get("origin").and_then(|v| v.to_str().ok()) == Some("http://wave.com");
    if !same_origin {
        return Response::builder().status(403).header("Content-Type", "text/plain").body(Cow::Borrowed(&b"Forbidden"[..])).unwrap();
    }

    let mut st = store.lock().unwrap();
    let mut changed = false;
    let out = match path.as_str() {
        "/api/state" => json!({
            "settings": st.settings, "themes": st.themes, "theme": st.theme(),
            "searchUrl": engine_url(&st.settings.search),
            "bookmarks": st.bookmarks.len(),
        }),
        "/api/history" => json!(st.history.iter().rev().take(2000).collect::<Vec<_>>()),
        "/api/history/delete" => {
            let (url, ts) = (s("url"), body["ts"].as_u64().unwrap_or(0));
            st.history.retain(|h| !(h.url == url && h.ts == ts));
            st.save_history();
            json!(true)
        }
        "/api/history/clear" => {
            st.history.clear();
            st.save_history();
            json!(true)
        }
        "/api/bookmarks" => json!(st.bookmarks.iter().rev().collect::<Vec<_>>()),
        "/api/bookmarks/remove" => {
            let url = s("url");
            st.bookmarks.retain(|b| b.url != url);
            st.save_bookmarks();
            changed = true;
            json!(true)
        }
        "/api/settings" => {
            if let Some(t) = body["theme"].as_str() {
                if st.themes.iter().any(|x| x["id"] == t) {
                    st.settings.theme = t.into();
                }
            }
            if let Some(e) = body["search"].as_str() {
                st.settings.search = e.into();
            }
            if let Some(m) = body["sleep"].as_u64() {
                st.settings.sleep_minutes = m.min(1440) as u32;
            }
            st.save_settings();
            changed = true;
            json!(true)
        }
        "/api/downloads" => json!(st.downloads.iter().rev().collect::<Vec<_>>()),
        "/api/downloads/remove" => {
            let id = s("id");
            st.downloads.retain(|d| d.id != id);
            st.save_downloads();
            changed = true;
            json!(true)
        }
        "/api/downloads/clear" => {
            st.downloads.retain(|d| d.state == "downloading");
            st.save_downloads();
            changed = true;
            json!(true)
        }
        "/api/downloads/open" | "/api/downloads/show" => {
            let id = s("id");
            match st.downloads.iter().find(|d| d.id == id && d.state == "done") {
                Some(d) if !std::path::Path::new(&d.path).exists() => json!({"error": "That file no longer exists."}),
                Some(d) if path.ends_with("/open") => {
                    let ext = std::path::Path::new(&d.path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                    // Never launch programs or scripts straight from the browser.
                    const RISKY: &[&str] = &["exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "lnk", "reg", "jar", "dll", "cpl", "msc", "pif", "appx", "msix"];
                    if RISKY.contains(&ext.as_str()) {
                        json!({"error": "For safety, programs and scripts are not opened from Wave. Use Show in folder."})
                    } else {
                        let _ = std::process::Command::new("explorer.exe").arg(&d.path).spawn();
                        json!(true)
                    }
                }
                Some(d) => {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", d.path)).spawn();
                    json!(true)
                }
                None => json!({"error": "Download not found."}),
            }
        }
        "/api/import/detect" => json!(import::detect()
            .iter()
            .map(|s| json!({"id": s.id, "name": s.name, "profile": s.profile, "bookmarks": s.has_bookmarks(), "history": s.has_history()}))
            .collect::<Vec<_>>()),
        "/api/import/run" => match import::run(&mut st, &s("id"), body["bookmarks"].as_bool().unwrap_or(false), body["history"].as_bool().unwrap_or(false)) {
            Ok((b, h)) => {
                changed = true;
                json!({"bookmarks": b, "history": h})
            }
            Err(e) => json!({"error": e}),
        },
        "/api/passwords" => match vault {
            Some(v) => json!(v
                .lock()
                .unwrap()
                .entries
                .iter()
                .map(|e| json!({"id": e.id, "origin": e.origin, "username": e.username, "updated": e.updated}))
                .collect::<Vec<_>>()),
            None => json!([]),
        },
        "/api/passwords/reveal" => match vault {
            Some(v) => match v.lock().unwrap().reveal(&s("id")) {
                Ok(p) => json!({"password": p}),
                Err(e) => json!({"error": e}),
            },
            None => json!({"error": "Passwords are not available in a private window."}),
        },
        "/api/passwords/remove" => {
            if let Some(v) = vault {
                v.lock().unwrap().remove(&s("id"));
            }
            json!(true)
        }
        "/api/passwords/clear" => {
            if let Some(v) = vault {
                v.lock().unwrap().clear();
            }
            json!(true)
        }
        "/api/extensions" => json!(st.extensions),
        "/api/extensions/clear-data" => {
            let id = s("id");
            st.ext_storage.remove(&id);
            st.save_ext_storage();
            json!(true)
        }
        "/api/extensions/toggle" => {
            let id = s("id");
            if let Some(e) = st.extensions.iter_mut().find(|e| e.id == id) {
                e.enabled = !e.enabled;
            }
            st.save_extensions();
            json!(true)
        }
        "/api/extensions/add" => {
            let name = s("name");
            if name.trim().is_empty() {
                json!({"error": "Give your extension a name."})
            } else {
                let matches: Vec<String> = match body["matches"].as_array() {
                    Some(a) => a.iter().filter_map(|m| m.as_str()).map(String::from).collect(),
                    None => s("matches")
                        .split(|c: char| c == ',' || c.is_whitespace())
                        .filter(|m| !m.is_empty())
                        .map(String::from)
                        .collect(),
                };
                let permissions: Vec<String> = body["permissions"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|p| p.as_str()).filter(|p| ["storage", "tabs", "bookmarks", "history"].contains(p)).map(String::from).collect())
                    .unwrap_or_default();
                let id = format!("custom-{}-{}", now(), st.extensions.len());
                st.extensions.push(Extension {
                    id,
                    name,
                    description: s("description"),
                    matches: if matches.is_empty() { vec!["<all_urls>".into()] } else { matches },
                    js: s("js"),
                    css: s("css"),
                    enabled: true,
                    builtin: false,
                    permissions,
                });
                st.save_extensions();
                json!(true)
            }
        }
        "/api/extensions/remove" => {
            let id = s("id");
            st.extensions.retain(|e| e.id != id || e.builtin);
            st.save_extensions();
            if st.ext_storage.remove(&id).is_some() {
                st.save_ext_storage();
            }
            json!(true)
        }
        _ => json!({"error": "not found"}),
    };
    drop(st);
    if changed {
        let _ = proxy.lock().unwrap().send_event(Ev::Refresh);
    }
    json_reply(out)
}
