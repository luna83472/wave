#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crypto;
mod extapi;
mod import;
mod instance;
mod pages;
mod passwd;
mod store;

use serde_json::{json, Value};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use store::{engine_url, ext_nonce, Store};
use tao::platform::windows::WindowBuilderExtWindows;
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Event, MouseButton, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{CursorIcon, Icon, ResizeDirection, WindowBuilder},
};
use wry::{PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
/// Purple/black variant of the logo, used only by private windows.
const LOGO_PRIVATE_PNG: &[u8] = include_bytes!("../assets/logo-purple.png");
const CHROME_HTML: &str = include_str!("../assets/chrome.html");
const MENU_HTML: &str = include_str!("../assets/menu.html");
/// Height of the tab strip + toolbar, in logical pixels.
const TOP: f64 = 88.0;
/// Thin border (logical px) left around the content so the borderless window can be resized.
const EDGE: f64 = 5.0;
/// Extra toolbar height while the find bar is open.
const FIND: f64 = 44.0;
/// Zoom steps, same as Chrome.
const ZOOM_LEVELS: [f64; 17] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

/// Runs in every page: forwards browser shortcuts to Wave even while a page has focus.
const KEYS_JS: &str = r#"(function(){if(window.top!==window||!window.ipc)return;
function send(m){m.t='__TOKEN__';window.ipc.postMessage(JSON.stringify(m));}
addEventListener('keydown',function(e){var k=(e.key||'').toLowerCase(),m=null;
if(e.ctrlKey&&!e.altKey){
if(e.shiftKey&&k==='n')m={cmd:'private'};else if(k==='+'||k==='=')m={cmd:'zoomin'};else if(k==='-'||k==='_')m={cmd:'zoomout'};else if(k==='0')m={cmd:'zoomreset'};
else if(!e.shiftKey){
if(k==='f')m={cmd:'findopen'};else if(k==='h')m={cmd:'open',page:'history'};else if(k==='j')m={cmd:'open',page:'downloads'};
else if(k==='d')m={cmd:'bookmark'};else if(k==='t')m={cmd:'new'};else if(k==='w')m={cmd:'close'};else if(k==='l')m={cmd:'focusurl'};
}}else if(k==='escape')m={cmd:'findclose'};
if(m){if(k!=='escape')e.preventDefault();send(m);}},true);
var last=0;
addEventListener('wheel',function(e){if(!e.ctrlKey)return;e.preventDefault();var n=Date.now();if(n-last<90)return;last=n;send({cmd:e.deltaY<0?'zoomin':'zoomout'});},{passive:false,capture:true});
})();"#;
/// Captures logins on submit and autofills saved ones; skipped entirely in private windows.
const PW_JS: &str = r#"(function(){if(window.top!==window||!window.ipc)return;
function send(m){m.t='__TOKEN__';window.ipc.postMessage(JSON.stringify(m));}
function guessUser(form,pw){
  var all=[].slice.call((form||document).querySelectorAll('input'));
  var i=all.indexOf(pw),cand=null;
  for(var j=i-1;j>=0;j--){var t=(all[j].type||'text').toLowerCase();if(t==='text'||t==='email'||t==='tel'){cand=all[j];break}if(t==='password')break}
  if(!cand)for(var k=0;k<all.length;k++){var t2=(all[k].type||'text').toLowerCase();if((t2==='text'||t2==='email')&&all[k]!==pw){cand=all[k];break}}
  return cand;
}
document.addEventListener('submit',function(e){
  try{
    var form=e.target,pw=form&&form.querySelector?form.querySelector('input[type=password]'):null;
    if(!pw||!pw.value)return;
    var u=guessUser(form,pw);
    if(!u||!u.value)return;
    send({cmd:'pwsave',origin:location.origin,username:u.value,password:pw.value});
  }catch(err){}
},true);
var fillData=null,tries=0;
function tryFill(){
  if(!fillData||!fillData.length)return false;
  var pws=[].slice.call(document.querySelectorAll('input[type=password]')),did=false;
  pws.forEach(function(pw){
    if(pw.value||pw.dataset.waveFilled)return;
    var entry=fillData[0],u=guessUser(pw.form,pw);
    pw.value=entry.password;pw.dataset.waveFilled='1';
    pw.dispatchEvent(new Event('input',{bubbles:true}));pw.dispatchEvent(new Event('change',{bubbles:true}));
    if(u&&!u.value){u.value=entry.username;u.dispatchEvent(new Event('input',{bubbles:true}));u.dispatchEvent(new Event('change',{bubbles:true}))}
    did=true;
  });
  return did;
}
window.__wavePwFill=function(json){try{fillData=JSON.parse(json)}catch(e){fillData=null}tryFill();};
var iv=setInterval(function(){tries++;if(tryFill()||tries>10)clearInterval(iv)},400);
send({cmd:'pwfillreq',origin:location.origin});
})();"#;
/// Wave's own pages are served from the local "wave.com" site (see pages.rs).
const SITE: &str = "http://wave.com";
const HOME: &str = "http://wave.com/newtab";

pub enum Ev {
    Ipc(String),
    Title(u32, String),
    Url(u32, String),
    NewTab(String),
    Loaded(u32, String),
    Refresh,
    Found(String),
    /// `wave.*` API call from extension code running in a tab.
    Ext(u32, String),
    /// Periodic check for idle background tabs.
    Tick,
    /// A later `wave.exe <url>` launch handed us a URL (empty = just show the window).
    External(String),
    /// A background tab was confirmed safe to unload.
    Sleep(u32),
    /// `pwsave`/`pwfillreq` from the password content script running in a tab.
    Pw(u32, String),
}

struct Tab {
    id: u32,
    title: String,
    url: String,
    /// `None` while the tab is asleep: its web view (and renderer process) is destroyed.
    view: Option<WebView>,
    last_active: Instant,
}

// Thin wrappers so call sites don't care whether the tab is asleep.
impl Tab {
    fn set_visible(&self, v: bool) {
        if let Some(w) = &self.view {
            let _ = w.set_visible(v);
        }
    }
    fn set_bounds(&self, r: Rect) {
        if let Some(w) = &self.view {
            let _ = w.set_bounds(r);
        }
    }
    fn evaluate_script(&self, js: &str) {
        if let Some(w) = &self.view {
            let _ = w.evaluate_script(js);
        }
    }
    fn evaluate_script_with_callback(&self, js: &str, cb: impl Fn(String) + Send + 'static) {
        if let Some(w) = &self.view {
            let _ = w.evaluate_script_with_callback(js, cb);
        }
    }
    fn load_url(&self, u: &str) {
        if let Some(w) = &self.view {
            let _ = w.load_url(u);
        }
    }
    fn zoom(&self, z: f64) {
        if let Some(w) = &self.view {
            let _ = w.zoom(z);
        }
    }
    fn reload(&self) {
        if let Some(w) = &self.view {
            let _ = w.reload();
        }
    }
    fn focus(&self) {
        if let Some(w) = &self.view {
            let _ = w.focus();
        }
    }
}

/// Run in a background tab before sleeping it: skip tabs that are playing media or hold typed input.
const SLEEP_CHECK_JS: &str = r#"(function(){try{
var m=[].some.call(document.querySelectorAll('video,audio'),function(x){return !x.paused&&!x.ended});
var f=[].some.call(document.querySelectorAll('textarea,input:not([type=hidden]):not([type=submit]):not([type=button]):not([type=checkbox]):not([type=radio])'),function(x){return x.value&&x.value.length>0});
var e=document.designMode==='on'||!!document.querySelector('[contenteditable=true]');
return (m||f||e)?'busy':'idle'}catch(e){return 'idle'}})()"#;

type Shared = Arc<Mutex<Store>>;
pub(crate) type Proxy = Arc<Mutex<EventLoopProxy<Ev>>>;

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Turn whatever the user typed into a URL: address, host name, wave:// page, or a search.
fn normalize(input: &str, search: &str) -> String {
    let s = input.trim();
    if let Some(p) = s.strip_prefix("wave://") {
        return format!("{SITE}/{}", p.trim_start_matches('/'));
    }
    let bare = s.trim_start_matches("http://").trim_start_matches("https://");
    if bare == "wave.com" || bare.starts_with("wave.com/") {
        return format!("http://{bare}"); // the local site is plain http by design
    }
    if s.contains("://") || s.starts_with("about:") || s.starts_with("data:") {
        s.to_string()
    } else if !s.contains(' ') && (s.contains('.') || s.starts_with("localhost")) {
        format!("https://{s}")
    } else {
        let q: String = s
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect();
        format!("{}{q}", engine_url(search))
    }
}

/// What the address bar shows for a tab's real URL.
fn display(u: &str) -> String {
    if u == HOME || u == format!("{SITE}/") || u == SITE || u.starts_with("data:") || u == "about:blank" {
        String::new()
    } else if let Some(p) = u.strip_prefix("http://wave.com/") {
        format!("wave://{p}")
    } else {
        u.to_string()
    }
}

/// Host name used as the key for remembered per-site zoom.
fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or("");
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit('@').next().unwrap_or("");
    auth.split(':').next().unwrap_or("").to_lowercase()
}

fn step_zoom(cur: f64, up: bool) -> f64 {
    if up {
        ZOOM_LEVELS.iter().copied().find(|&l| l > cur + 0.001).unwrap_or(5.0)
    } else {
        ZOOM_LEVELS.iter().rev().copied().find(|&l| l < cur - 0.001).unwrap_or(0.25)
    }
}

fn is_internal(u: &str) -> bool {
    u.starts_with(SITE)
}

fn tab_bounds(w: f64, h: f64, i: f64, top: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(i, i + top).into(),
        size: LogicalSize::new((w - 2.0 * i).max(1.0), (h - top - 2.0 * i).max(1.0)).into(),
    }
}

fn chrome_bounds(w: f64, i: f64, top: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(i, i).into(),
        size: LogicalSize::new((w - 2.0 * i).max(1.0), top).into(),
    }
}

/// Positions the toolbar and every tab for the current window size / maximized / find-bar state.
fn relayout(window: &tao::window::Window, chrome: &WebView, tabs: &[Tab], find: bool) {
    let s = window.inner_size().to_logical::<f64>(window.scale_factor());
    let i = if window.is_maximized() { 0.0 } else { EDGE };
    let top = TOP + if find { FIND } else { 0.0 };
    let _ = chrome.set_bounds(chrome_bounds(s.width, i, top));
    for t in tabs {
        let _ = t.set_bounds(tab_bounds(s.width, s.height, i, top));
    }
}

fn edge_dir(x: f64, y: f64, w: f64, h: f64) -> Option<ResizeDirection> {
    let c = 12.0; // corner size
    let (l, r, t, b) = (x < EDGE, x >= w - EDGE, y < EDGE, y >= h - EDGE);
    let (lc, rc, tc, bc) = (x < c, x >= w - c, y < c, y >= h - c);
    match (l, r, t, b) {
        (_, _, true, _) if lc => Some(ResizeDirection::NorthWest),
        (_, _, true, _) if rc => Some(ResizeDirection::NorthEast),
        (_, _, _, true) if lc => Some(ResizeDirection::SouthWest),
        (_, _, _, true) if rc => Some(ResizeDirection::SouthEast),
        (true, _, _, _) if tc => Some(ResizeDirection::NorthWest),
        (true, _, _, _) if bc => Some(ResizeDirection::SouthWest),
        (_, true, _, _) if tc => Some(ResizeDirection::NorthEast),
        (_, true, _, _) if bc => Some(ResizeDirection::SouthEast),
        (true, ..) => Some(ResizeDirection::West),
        (_, true, ..) => Some(ResizeDirection::East),
        (_, _, true, _) => Some(ResizeDirection::North),
        (_, _, _, true) => Some(ResizeDirection::South),
        _ => None,
    }
}

fn hex_rgba(h: &str) -> Option<(u8, u8, u8, u8)> {
    let h = h.trim_start_matches('#');
    let v = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some((v(0)?, v(2)?, v(4)?, 255))
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
}

/// The three-dot menu: a small child web view that floats above the page, closed on blur.
fn make_menu(window: &tao::window::Window, proxy: &Proxy, ctx: &mut WebContext, private: bool, theme: &Value) -> WebView {
    let s = window.inner_size().to_logical::<f64>(window.scale_factor());
    let i = if window.is_maximized() { 0.0 } else { EDGE };
    let (w, h) = (292.0, if private { 208.0 } else { 334.0 });
    let vars: String = ["bg", "bar", "tab", "fg", "mut", "line", "accent"]
        .iter()
        .map(|k| format!("--{k}:{};", theme[*k].as_str().unwrap_or("#000")))
        .collect();
    let html = MENU_HTML.replace("__VARS__", &vars).replace("__PRIVATE__", if private { "true" } else { "false" });
    let p = proxy.clone();
    WebViewBuilder::new_with_web_context(ctx)
        .with_incognito(private)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_bounds(Rect {
            // 8px of extra room on every side so the rounded corners and shadow can draw
            position: LogicalPosition::new((s.width - i - w - 10.0 - 8.0).max(0.0), i + TOP - 6.0 - 8.0).into(),
            size: LogicalSize::new(w + 16.0, h + 16.0).into(),
        })
        .with_html(html)
        .with_ipc_handler(move |r| {
            let _ = p.lock().unwrap().send_event(Ev::Ipc(r.body().clone()));
        })
        .build_as_child(window)
        .expect("failed to create menu")
}

/// Random per-run secret. Page scripts never see it, so they cannot drive the browser over IPC.
pub(crate) fn secret() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..4).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect()
}

/// A command-line argument as a URL: existing files become file:// URLs, the rest is left to `normalize`.
fn arg_to_url(a: &str) -> String {
    let p = std::path::Path::new(a);
    if p.is_file() {
        if let Ok(abs) = std::fs::canonicalize(p) {
            let s = abs.to_string_lossy().replace('\\', "/");
            let s = s.trim_start_matches("//?/");
            let enc: String = s
                .bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => (b as char).to_string(),
                    _ => format!("%{b:02X}"),
                })
                .collect();
            return format!("file:///{enc}");
        }
    }
    a.to_string()
}

fn make_tab(window: &tao::window::Window, proxy: &Proxy, store: &Shared, vault: &Option<Arc<Mutex<passwd::Vault>>>, id: u32, url: String, token: &str, ctx: &mut WebContext, private: bool) -> WebView {
    let tok = token.to_string();
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let send = |p: &Proxy, e: Ev| {
        let _ = p.lock().unwrap().send_event(e);
    };
    let (p1, p2, p3, p4) = (proxy.clone(), proxy.clone(), proxy.clone(), proxy.clone());
    let (st, pp, vt) = (store.clone(), proxy.clone(), vault.clone());
    let (ds, dp, cs, cp, ip) = (store.clone(), proxy.clone(), store.clone(), proxy.clone(), proxy.clone());
    WebViewBuilder::new_with_web_context(ctx)
        .with_incognito(private)
        .with_hotkeys_zoom(false) // Wave handles zoom itself (per-site memory)
        .with_initialization_script(if private {
            KEYS_JS.replace("__TOKEN__", token)
        } else {
            format!("{}\n{}", KEYS_JS.replace("__TOKEN__", token), PW_JS.replace("__TOKEN__", token))
        })
        .with_ipc_handler(move |r| {
            // Web pages can post here too: only accept extension calls and token-signed shortcuts.
            let body = r.body();
            let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let ev = match v["cmd"].as_str() {
                Some("ext") => Ev::Ext(id, body.clone()),
                Some("findopen" | "findclose" | "open" | "bookmark" | "new" | "close" | "focusurl" | "zoomin" | "zoomout" | "zoomreset" | "private")
                    if v["t"].as_str() == Some(tok.as_str()) =>
                {
                    Ev::Ipc(body.clone())
                }
                Some("pwsave" | "pwfillreq") if v["t"].as_str() == Some(tok.as_str()) => Ev::Pw(id, body.clone()),
                _ => return,
            };
            let _ = ip.lock().unwrap().send_event(ev);
        })
        .with_download_started_handler(move |url, path| {
            // Never overwrite: "file.zip" -> "file (1).zip"
            let mut n = 1;
            let orig = path.clone();
            while path.exists() {
                let stem = orig.file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                let ext = orig.extension().map(|x| format!(".{}", x.to_string_lossy())).unwrap_or_default();
                *path = orig.with_file_name(format!("{stem} ({n}){ext}"));
                n += 1;
            }
            ds.lock().unwrap().start_download(&url, path);
            let _ = dp.lock().unwrap().send_event(Ev::Refresh);
            true
        })
        .with_download_completed_handler(move |url, path, ok| {
            cs.lock().unwrap().finish_download(&url, path.as_deref(), ok);
            let _ = cp.lock().unwrap().send_event(Ev::Refresh);
        })
        .with_bounds(tab_bounds(size.width, size.height, EDGE, TOP))
        .with_custom_protocol("wave".into(), move |_, req| pages::handle(&st, &pp, &vt, req))
        .with_document_title_changed_handler(move |t| send(&p1, Ev::Title(id, t)))
        .with_navigation_handler(move |u| {
            let _ = p2.lock().unwrap().send_event(Ev::Url(id, u));
            true
        })
        .with_new_window_req_handler(move |u, _| {
            let _ = p3.lock().unwrap().send_event(Ev::NewTab(u));
            wry::NewWindowResponse::Deny
        })
        .with_on_page_load_handler(move |e, u| {
            if matches!(e, PageLoadEvent::Finished) {
                let _ = p4.lock().unwrap().send_event(Ev::Loaded(id, u));
            }
        })
        .with_url(url)
        .build_as_child(window)
        .expect("failed to create tab")
}

fn main() {
    // `wave.exe [--private] [url|file]`
    let args: Vec<String> = std::env::args().skip(1).collect();
    let private = args.iter().any(|a| a == "--private");
    let arg = args.iter().find(|a| !a.starts_with("--")).map(|a| arg_to_url(a));
    // Normal windows share one instance: if Wave is already running, hand it the link and exit.
    // Private windows are always their own process.
    if !private && instance::forward(arg.as_deref().unwrap_or("")) {
        return;
    }
    // Private windows keep their browsing data in a throwaway folder that is deleted afterwards.
    let private_dir = std::env::temp_dir().join(format!("wave-private-{}", std::process::id()));
    if private {
        if let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("wave-private-") && e.path() != private_dir {
                    let _ = std::fs::remove_dir_all(e.path()); // leftovers from crashed sessions; fails harmlessly if in use
                }
            }
        }
    }
    if private {
        // Separate taskbar identity, so private windows show their own (purple) icon instead of
        // being grouped under the normal Wave button.
        let id: Vec<u16> = "Wave.Private".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
    }
    let mut ctx = WebContext::new(if private { Some(private_dir.clone()) } else { None });
    let store: Shared = Arc::new(Mutex::new(Store::load(private)));
    // Saved passwords are kept entirely separate from Store, and are never created, loaded or
    // touched in any way for a private window.
    let vault: Option<Arc<Mutex<passwd::Vault>>> = if private { None } else { Some(Arc::new(Mutex::new(passwd::Vault::load()))) };
    let token = secret();
    let logo_png = if private { LOGO_PRIVATE_PNG } else { LOGO_PNG };
    let logo = format!("data:image/png;base64,{}", b64(logo_png));
    let chrome_html = CHROME_HTML.replace("__LOGO__", &logo);

    let icon = image::load_from_memory(logo_png).ok().and_then(|i| {
        let i = i.to_rgba8();
        let (w, h) = i.dimensions();
        Icon::from_rgba(i.into_raw(), w, h).ok()
    });

    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy: Proxy = Arc::new(Mutex::new(event_loop.create_proxy()));
    let window = WindowBuilder::new()
        .with_title(if private { "Wave (Private)" } else { "Wave" })
        .with_window_icon(icon.clone())
        .with_taskbar_icon(icon)
        .with_decorations(false)
        .with_background_color((20, 20, 20, 255))
        .with_inner_size(LogicalSize::new(1280.0, 820.0))
        .build(&event_loop)
        .unwrap();

    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let ipc_proxy = proxy.clone();
    let chrome = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_incognito(private)
        .with_bounds(chrome_bounds(size.width, EDGE, TOP))
        .with_html(chrome_html)
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.lock().unwrap().send_event(Ev::Ipc(req.body().clone()));
        })
        .build_as_child(&window)
        .unwrap();

    if !private {
        instance::listen(proxy.clone());
    }
    {
        let tp = proxy.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(15));
            if tp.lock().unwrap().send_event(Ev::Tick).is_err() {
                break;
            }
        });
    }

    let mut tabs: Vec<Tab> = Vec::new();
    let mut active: u32 = 0;
    let mut next_id: u32 = 1;
    let mut edge: Option<ResizeDirection> = None;
    let mut find_open = false;
    let mut menu: Option<WebView> = None;
    let mut menu_closed: Option<Instant> = None;

    // Push tab list, theme and bookmark state to the toolbar; tint the window border to match.
    let push = |tabs: &Vec<Tab>, active: u32, chrome: &WebView, window: &tao::window::Window, store: &Shared| {
        let st = store.lock().unwrap();
        let list: Vec<Value> = tabs
            .iter()
            .map(|t| json!({"id": t.id, "title": t.title, "url": display(&t.url), "sleeping": t.view.is_none()}))
            .collect();
        let cur = tabs.iter().find(|t| t.id == active).map(|t| t.url.as_str()).unwrap_or("");
        let theme = st.theme();
        if let Some(c) = theme["bg"].as_str().and_then(hex_rgba) {
            window.set_background_color(Some(c));
        }
        let s = json!({"tabs": list, "active": active, "theme": theme, "bookmarked": st.is_bookmarked(cur), "downloading": st.downloading(), "private": st.private, "zoom": (st.zoom_for(&host_of(cur)) * 100.0).round()});
        let _ = chrome.evaluate_script(&format!("window.wave&&wave.state({s})"));
    };

    // `wave.exe <url>` opens that address in the first tab.
    let start = match arg {
        Some(a) => {
            let search = store.lock().unwrap().settings.search.clone();
            normalize(&a, &search)
        }
        None => HOME.to_string(),
    };
    tabs.push(Tab { id: 0, title: "New Tab".into(), url: start.clone(), view: Some(make_tab(&window, &proxy, &store, &vault, 0, start, &token, &mut ctx, private)), last_active: Instant::now() });

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            Event::LoopDestroyed => {
                if private {
                    // delete the private profile folder after the webview releases its file handles
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("cmd")
                        .raw_arg(format!("/C ping -n 6 127.0.0.1 >nul & rmdir /s /q \"{}\"", private_dir.display()))
                        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                        .spawn();
                }
            }
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => {
                menu = None;
                relayout(&window, &chrome, &tabs, find_open);
                let _ = chrome.evaluate_script(&format!("window.wave&&wave.max({})", window.is_maximized()));
            }
            Event::WindowEvent { event: WindowEvent::CursorMoved { position, .. }, .. } => {
                let sf = window.scale_factor();
                let (p, s) = (position.to_logical::<f64>(sf), window.inner_size().to_logical::<f64>(sf));
                edge = if window.is_maximized() { None } else { edge_dir(p.x, p.y, s.width, s.height) };
                window.set_cursor_icon(match edge {
                    Some(ResizeDirection::North | ResizeDirection::South) => CursorIcon::NsResize,
                    Some(ResizeDirection::East | ResizeDirection::West) => CursorIcon::EwResize,
                    Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::NwseResize,
                    Some(_) => CursorIcon::NeswResize,
                    None => CursorIcon::Default,
                });
            }
            Event::WindowEvent { event: WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }, .. } => {
                if let Some(d) = edge {
                    let _ = window.drag_resize_window(d);
                }
            }
            Event::UserEvent(ev) => {
                let prev_active = active;
                // Opens a new foreground tab.
                let mut open = |tabs: &mut Vec<Tab>, url: String| {
                    let id = next_id;
                    next_id += 1;
                    for t in tabs.iter() {
                        let _ = t.set_visible(false);
                    }
                    tabs.push(Tab { id, title: "New Tab".into(), url: url.clone(), view: Some(make_tab(&window, &proxy, &store, &vault, id, url, &token, &mut ctx, private)), last_active: Instant::now() });
                    id
                };
                match ev {
                    Ev::Refresh => {}
                    Ev::External(u) => {
                        window.set_minimized(false);
                        window.set_focus();
                        if !u.trim().is_empty() {
                            let search = store.lock().unwrap().settings.search.clone();
                            active = open(&mut tabs, normalize(&u, &search));
                        }
                    }
                    Ev::Tick => {
                        let (mins, busy) = {
                            let st = store.lock().unwrap();
                            (st.settings.sleep_minutes, st.downloading() > 0)
                        };
                        if mins > 0 && !busy {
                            let limit = Duration::from_secs(mins as u64 * 60);
                            for t in tabs.iter().filter(|t| t.id != active && t.view.is_some() && t.last_active.elapsed() > limit) {
                                let (p, id) = (proxy.clone(), t.id);
                                t.evaluate_script_with_callback(SLEEP_CHECK_JS, move |r| {
                                    if r.contains("idle") {
                                        let _ = p.lock().unwrap().send_event(Ev::Sleep(id));
                                    }
                                });
                            }
                        }
                    }
                    Ev::Sleep(id) => {
                        let busy = store.lock().unwrap().downloading() > 0;
                        if id != active && !busy {
                            if let Some(t) = tabs.iter_mut().find(|t| t.id == id) {
                                t.view = None; // drops the web view, freeing its renderer process
                            }
                        }
                    }
                    Ev::Found(r) => {
                        let _ = chrome.evaluate_script(&format!("window.wave&&wave.found({})", r.trim().parse::<i64>().unwrap_or(0)));
                    }
                    Ev::Title(id, t) => {
                        if let Some(tab) = tabs.iter_mut().find(|x| x.id == id) {
                            tab.title = t.clone();
                            if !is_internal(&tab.url) {
                                store.lock().unwrap().set_title(&tab.url, &t);
                            }
                        }
                    }
                    Ev::Url(id, u) => {
                        if let Some(tab) = tabs.iter_mut().find(|x| x.id == id) {
                            tab.url = u.clone();
                            tab.zoom(store.lock().unwrap().zoom_for(&host_of(&u)));
                            if (u.starts_with("http://") || u.starts_with("https://")) && !is_internal(&u) {
                                store.lock().unwrap().add_history(&u, "");
                            }
                        }
                    }
                    Ev::Loaded(id, u) => {
                        if let Some(tab) = tabs.iter().find(|x| x.id == id) {
                            tab.zoom(store.lock().unwrap().zoom_for(&host_of(&u)));
                        }
                        let script = store.lock().unwrap().script_for(&u, id, &token);
                        if let (Some(s), Some(tab)) = (script, tabs.iter().find(|x| x.id == id)) {
                            let _ = tab.evaluate_script(&s);
                        }
                    }
                    Ev::Pw(tab_id, body) => {
                        if let Some(vault) = &vault {
                            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                            let origin = v["origin"].as_str().unwrap_or("").to_string();
                            match v["cmd"].as_str().unwrap_or("") {
                                "pwsave" => {
                                    let (user, pass) = (v["username"].as_str().unwrap_or(""), v["password"].as_str().unwrap_or(""));
                                    if !origin.is_empty() && !user.is_empty() && !pass.is_empty() {
                                        vault.lock().unwrap().upsert(&origin, user, pass);
                                        if let Some(t) = tabs.iter().find(|t| t.id == tab_id) {
                                            let host = host_of(&origin);
                                            let msg = serde_json::to_string(&format!("Wave saved your password for {host}")).unwrap_or_default();
                                            t.evaluate_script(&format!(
                                                "(function(){{try{{var d=document.createElement('div');d.textContent={msg};d.style.cssText='position:fixed;right:16px;bottom:16px;z-index:2147483647;background:#1e1e1e;color:#fff;font:13px -apple-system,Segoe UI,sans-serif;padding:10px 16px;border-radius:10px;box-shadow:0 4px 18px rgba(0,0,0,.35);transition:opacity .4s';document.body.appendChild(d);setTimeout(function(){{d.style.opacity=0;setTimeout(function(){{d.remove()}},400)}},3500)}}catch(e){{}}}})()"
                                            ));
                                        }
                                    }
                                }
                                "pwfillreq" => {
                                    if !origin.is_empty() {
                                        let entries = vault.lock().unwrap().for_origin(&origin);
                                        if !entries.is_empty() {
                                            if let Some(t) = tabs.iter().find(|t| t.id == tab_id) {
                                                let list: Vec<Value> = entries.iter().map(|(u, p)| json!({"username": u, "password": p})).collect();
                                                let json = serde_json::to_string(&serde_json::to_string(&list).unwrap_or_default()).unwrap_or_default();
                                                t.evaluate_script(&format!("window.__wavePwFill&&window.__wavePwFill({json})"));
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    Ev::NewTab(u) => active = open(&mut tabs, u),
                    Ev::Ext(tab_id, body) => {
                        let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                        let (ext, nonce) = (v["ext"].as_str().unwrap_or(""), v["nonce"].as_str().unwrap_or(""));
                        let mut to_open = None;
                        if nonce == ext_nonce(&token, ext, tab_id) {
                            if let Some(tab) = tabs.iter().find(|t| t.id == tab_id) {
                                let ctx = extapi::Ctx { url: tab.url.clone(), title: tab.title.clone() };
                                let out = extapi::call(&mut store.lock().unwrap(), ext, v["method"].as_str().unwrap_or(""), &v["args"], &ctx);
                                let (ok, val) = match out.result {
                                    Ok(x) => (true, x),
                                    Err(e) => (false, Value::String(e)),
                                };
                                let key = serde_json::to_string(&format!("__wave_{nonce}")).unwrap();
                                let rid = v["rid"].as_u64().unwrap_or(0);
                                let _ = tab.evaluate_script(&format!("window[{key}]&&window[{key}]({rid},{ok},{val})"));
                                to_open = out.open_tab;
                            }
                        }
                        if let Some(u) = to_open {
                            active = open(&mut tabs, u);
                        }
                    }
                    Ev::Ipc(body) => {
                        let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                        let id = v["id"].as_u64().map(|n| n as u32);
                        match v["cmd"].as_str().unwrap_or("") {
                            "new" => active = open(&mut tabs, HOME.into()),
                            "open" => {
                                let page = v["page"].as_str().unwrap_or("").to_string();
                                active = open(&mut tabs, format!("{SITE}/{page}"));
                            }
                            "bookmark" => {
                                if let Some(t) = tabs.iter().find(|t| t.id == active) {
                                    if !is_internal(&t.url) {
                                        store.lock().unwrap().toggle_bookmark(&t.url, &t.title);
                                    }
                                }
                            }
                            "switch" => {
                                if let Some(id) = id {
                                    for t in &tabs {
                                        let _ = t.set_visible(t.id == id);
                                    }
                                    active = id;
                                }
                            }
                            "close" => {
                                let id = id.unwrap_or(active);
                                if tabs.len() <= 1 {
                                    *flow = ControlFlow::Exit;
                                } else if let Some(i) = tabs.iter().position(|t| t.id == id) {
                                    tabs.remove(i);
                                    if active == id {
                                        let n = &tabs[i.saturating_sub(1).min(tabs.len() - 1)];
                                        let _ = n.set_visible(true);
                                        active = n.id;
                                    }
                                }
                            }
                            "nav" => {
                                let search = store.lock().unwrap().settings.search.clone();
                                if let (Some(u), Some(t)) = (v["url"].as_str(), tabs.iter_mut().find(|t| t.id == active)) {
                                    let u = normalize(u, &search);
                                    t.url = u.clone();
                                    let _ = t.load_url(&u);
                                }
                            }
                            c @ ("zoomin" | "zoomout" | "zoomreset") => {
                                if let Some(t) = tabs.iter().find(|t| t.id == active) {
                                    let host = host_of(&t.url);
                                    let mut st = store.lock().unwrap();
                                    let cur = st.zoom_for(&host);
                                    let z = match c {
                                        "zoomin" => step_zoom(cur, true),
                                        "zoomout" => step_zoom(cur, false),
                                        _ => 1.0,
                                    };
                                    st.set_zoom(&host, z);
                                    drop(st);
                                    t.zoom(z);
                                }
                            }
                            "findopen" => {
                                find_open = true;
                                relayout(&window, &chrome, &tabs, true);
                                let _ = chrome.focus();
                                let _ = chrome.evaluate_script("window.wave&&wave.openFind()");
                            }
                            "findclose" => {
                                if find_open {
                                    find_open = false;
                                    relayout(&window, &chrome, &tabs, false);
                                    let _ = chrome.evaluate_script("window.wave&&wave.closeFind()");
                                    if let Some(t) = tabs.iter().find(|t| t.id == active) {
                                        let _ = t.evaluate_script("getSelection().removeAllRanges()");
                                        let _ = t.focus();
                                    }
                                }
                            }
                            "find" => {
                                if let Some(t) = tabs.iter().find(|t| t.id == active) {
                                    let q = serde_json::to_string(v["q"].as_str().unwrap_or("")).unwrap();
                                    let js = format!(
                                        "(function(q,back,fresh){{if(!q){{getSelection().removeAllRanges();return 0}}var t=(document.body&&document.body.innerText||'').toLowerCase(),l=q.toLowerCase(),n=0,i=0;while((i=t.indexOf(l,i))>=0){{n++;i+=l.length}}if(fresh)getSelection().removeAllRanges();window.find(q,false,back,true,false,false,false);return n}})({q},{},{})",
                                        v["back"].as_bool().unwrap_or(false),
                                        v["fresh"].as_bool().unwrap_or(false)
                                    );
                                    let p = proxy.clone();
                                    let _ = t.evaluate_script_with_callback(&js, move |r| {
                                        let _ = p.lock().unwrap().send_event(Ev::Found(r));
                                    });
                                }
                            }
                            "focusurl" => {
                                let _ = chrome.focus();
                                let _ = chrome.evaluate_script("window.wave&&wave.focusUrl()");
                            }
                            "menu" => {
                                if menu.is_some() {
                                    menu = None;
                                    menu_closed = Some(Instant::now());
                                } else if menu_closed.map_or(true, |t| t.elapsed() > Duration::from_millis(300)) {
                                    // (the click that closes a menu by blurring it must not instantly reopen it)
                                    let theme = store.lock().unwrap().theme();
                                    let m = make_menu(&window, &proxy, &mut ctx, private, &theme);
                                    let _ = m.focus();
                                    menu = Some(m);
                                }
                            }
                            "menuclose" => {
                                if menu.take().is_some() {
                                    menu_closed = Some(Instant::now());
                                }
                            }
                            "private" => {
                                if let Ok(exe) = std::env::current_exe() {
                                    let _ = std::process::Command::new(exe).arg("--private").spawn();
                                }
                            }
                            "drag" => {
                                let _ = window.drag_window();
                            }
                            "min" => window.set_minimized(true),
                            "max" => window.set_maximized(!window.is_maximized()),
                            "quit" => *flow = ControlFlow::Exit,
                            "back" => if let Some(t) = tabs.iter().find(|t| t.id == active) { let _ = t.evaluate_script("history.back()"); },
                            "fwd" => if let Some(t) = tabs.iter().find(|t| t.id == active) { let _ = t.evaluate_script("history.forward()"); },
                            "reload" => if let Some(t) = tabs.iter().find(|t| t.id == active) { let _ = t.reload(); },
                            _ => {}
                        }
                    }
                }
                // Whatever tab is active must be awake: rebuild its web view from the saved URL.
                if let Some(t) = tabs.iter_mut().find(|t| t.id == active) {
                    t.last_active = Instant::now();
                    if t.view.is_none() {
                        t.view = Some(make_tab(&window, &proxy, &store, &vault, t.id, t.url.clone(), &token, &mut ctx, private));
                        relayout(&window, &chrome, &tabs, find_open);
                    }
                }
                if menu.is_some() && active != prev_active {
                    menu = None;
                }
                if find_open && active != prev_active {
                    find_open = false;
                    relayout(&window, &chrome, &tabs, false);
                    let _ = chrome.evaluate_script("window.wave&&wave.closeFind()");
                }
                push(&tabs, active, &chrome, &window, &store);
            }
            _ => {}
        }
    });
}
