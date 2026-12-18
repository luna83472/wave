//! Persistent browser data, stored as JSON in %APPDATA%\Wave.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const THEMES: &str = include_str!("../assets/themes.json");
const MAX_HISTORY: usize = 5000;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone)]
pub struct HistoryItem {
    pub url: String,
    pub title: String,
    pub ts: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    pub ts: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Download {
    pub id: String,
    pub url: String,
    pub name: String,
    pub path: String,
    pub ts: u64,
    pub size: u64,
    /// "downloading", "done" or "failed"
    pub state: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Settings {
    pub theme: String,
    pub search: String,
    /// Minutes before an unused background tab is unloaded (0 = never).
    #[serde(default = "default_sleep")]
    pub sleep_minutes: u32,
}

fn default_sleep() -> u32 {
    5
}

impl Default for Settings {
    fn default() -> Self {
        Settings { theme: "wave-dark".into(), search: "duckduckgo".into(), sleep_minutes: default_sleep() }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub description: String,
    pub matches: Vec<String>,
    pub js: String,
    pub css: String,
    pub enabled: bool,
    pub builtin: bool,
    /// API permissions the extension may use: storage, tabs, bookmarks, history.
    #[serde(default)]
    pub permissions: Vec<String>,
}

pub struct Store {
    dir: PathBuf,
    /// Private window: nothing is written to disk and extensions are off.
    pub private: bool,
    pub history: Vec<HistoryItem>,
    pub bookmarks: Vec<Bookmark>,
    pub settings: Settings,
    pub extensions: Vec<Extension>,
    pub downloads: Vec<Download>,
    /// Per-extension key/value storage, keyed by extension id.
    pub ext_storage: serde_json::Map<String, Value>,
    /// Remembered page zoom per host name (1.0 = 100%).
    pub zoom: HashMap<String, f64>,
    pub themes: Vec<Value>,
}

/// %APPDATA%\Wave, created on demand.
pub fn data_dir() -> PathBuf {
    let dir = PathBuf::from(std::env::var("APPDATA").unwrap_or_else(|_| ".".into())).join("Wave");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn engine_url(id: &str) -> &'static str {
    match id {
        "google" => "https://www.google.com/search?q=",
        "bing" => "https://www.bing.com/search?q=",
        "brave" => "https://search.brave.com/search?q=",
        _ => "https://duckduckgo.com/?q=",
    }
}

/// Wildcard match where `*` matches any run of characters.
fn glob(p: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (p.chars().collect(), s.chars().collect());
    let (mut pi, mut si, mut star, mut mark) = (0, 0, None, 0);
    while si < s.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if pi < p.len() && p[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn builtins() -> Vec<Extension> {
    let mk = |id: &str, name: &str, description: &str, js: &str, css: &str, permissions: &[&str]| Extension {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        matches: vec!["<all_urls>".into()],
        js: js.into(),
        css: css.into(),
        enabled: false,
        builtin: true,
        permissions: permissions.iter().map(|p| p.to_string()).collect(),
    };
    vec![
        mk(
            "night-mode",
            "Night Mode",
            "Inverts bright pages into a dark version while keeping images and video natural.",
            "",
            "html{filter:invert(1) hue-rotate(180deg)!important;background:#fff}img,video,canvas,picture,svg image{filter:invert(1) hue-rotate(180deg)!important}",
            &[],
        ),
        mk(
            "ad-shield",
            "Ad Shield",
            "Blocks requests to ad and tracker networks (including video ads in players) and hides leftover ad slots.",
            "if(window.top!==window)return;var D=['trafficjunky','exoclick','exosrv','juicyads','magsrv','adtng','doubleclick','googlesyndication','adnxs','taboola','outbrain','popads','propellerads','adsterra','clickadu','hilltopads','realsrv','tsyndicate','plugrush','trafficstars','a-ads'];function bad(u){u=(u||'').toLowerCase();for(var i=0;i<D.length;i++)if(u.indexOf(D[i])>-1)return true;return false}function hide(el){var p=el;for(var i=0;i<3&&p.parentElement&&p.parentElement!==document.body&&p.parentElement.children.length===1;i++)p=p.parentElement;p.style.setProperty('display','none','important')}function sweep(){[].forEach.call(document.querySelectorAll('iframe,a[href],img[src]'),function(e){if(bad(e.src||e.href))hide(e)})}sweep();var n=0,t=setInterval(function(){sweep();if(++n>12)clearInterval(t)},1000);",
            "ins.adsbygoogle,[id^=google_ads],[id*=div-gpt-ad],iframe[src*=doubleclick],iframe[src*=googlesyndication],iframe[src*=trafficjunky],iframe[src*=exoclick],iframe[src*=juicyads],iframe[src*=magsrv],iframe[src*=adtng],.adsbygoogle,.ad-container,.ad-banner,.ad-slot,.ad-unit,.ad-wrapper,.ads-wrapper,.adsbox,.advert,[data-ad],[data-ad-slot],[class*=advertisement],[aria-label=Advertisement]{display:none!important}",
            &[],
        ),
        mk(
            "focus-reader",
            "Focus Reader",
            "Centers article text in a comfortable column with larger type.",
            "",
            "article,main,[role=main]{max-width:760px!important;margin-left:auto!important;margin-right:auto!important;font-size:1.12em!important;line-height:1.75!important}aside,[role=complementary]{display:none!important}",
            &[],
        ),
        mk(
            "page-stats",
            "Page Stats",
            "Shows a small word count and reading time badge in the corner of every page.",
            "if(window.top!==window)return;var t=(document.body&&document.body.innerText||'').trim();var w=t?t.split(/\\s+/).length:0;if(w<80)return;var d=document.createElement('div');d.textContent=w.toLocaleString()+' words · '+Math.max(1,Math.round(w/220))+' min read';d.style.cssText='position:fixed;right:14px;bottom:14px;z-index:2147483647;background:rgba(20,20,20,.9);color:#fff;font:12px Segoe UI,sans-serif;padding:7px 12px;border-radius:999px;box-shadow:0 2px 10px rgba(0,0,0,.4)';d.onclick=function(){d.remove()};document.body.appendChild(d);",
            "",
            &[],
        ),
        mk(
            "visit-counter",
            "Visit Counter",
            "Shows a brief toast with how many times you have visited a site. Example of the storage API.",
            "if(window.top!==window||!document.body)return;var h=location.hostname;wave.storage.get('visits',{}).then(function(v){v[h]=(v[h]||0)+1;wave.storage.set('visits',v);var d=document.createElement('div');d.textContent='Visit #'+v[h]+' to '+h;d.style.cssText='position:fixed;left:14px;bottom:14px;z-index:2147483647;background:rgba(20,20,20,.92);color:#fff;font:12px Segoe UI,sans-serif;padding:7px 12px;border-radius:999px;transition:opacity .4s';document.body.appendChild(d);setTimeout(function(){d.style.opacity=0;setTimeout(function(){d.remove()},500)},3000)})",
            "",
            &["storage"],
        ),
    ]
}

impl Store {
    pub fn load(private: bool) -> Store {
        let dir = data_dir();
        fn read<T: for<'a> Deserialize<'a> + Default>(d: &PathBuf, n: &str) -> T {
            fs::read_to_string(d.join(n)).ok().and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()).unwrap_or_default()
        }
        let mut s = Store {
            private,
            history: read(&dir, "history.json"),
            bookmarks: read(&dir, "bookmarks.json"),
            settings: read(&dir, "settings.json"),
            extensions: read(&dir, "extensions.json"),
            downloads: read(&dir, "downloads.json"),
            ext_storage: read(&dir, "ext-storage.json"),
            zoom: read(&dir, "zoom.json"),
            themes: serde_json::from_str(THEMES).unwrap_or_default(),
            dir,
        };
        if private {
            // A private window starts empty and never remembers anything.
            s.history.clear();
            s.downloads.clear();
            s.ext_storage.clear();
        }
        // A download that was still running when Wave last closed can never finish.
        for d in s.downloads.iter_mut().filter(|d| d.state == "downloading") {
            d.state = "failed".into();
        }
        // Keep built-in extensions in sync with this build, preserving the user's enabled flag.
        for b in builtins() {
            match s.extensions.iter_mut().find(|e| e.id == b.id) {
                Some(e) => {
                    let en = e.enabled;
                    *e = b;
                    e.enabled = en;
                }
                None => s.extensions.push(b),
            }
        }
        s
    }

    fn save<T: Serialize>(&self, name: &str, v: &T) {
        if self.private {
            return;
        }
        if let Ok(j) = serde_json::to_string(v) {
            let _ = fs::write(self.dir.join(name), j);
        }
    }
    pub fn save_history(&self) {
        self.save("history.json", &self.history)
    }
    pub fn save_bookmarks(&self) {
        self.save("bookmarks.json", &self.bookmarks)
    }
    pub fn save_settings(&self) {
        self.save("settings.json", &self.settings)
    }
    pub fn save_extensions(&self) {
        self.save("extensions.json", &self.extensions)
    }

    pub fn zoom_for(&self, host: &str) -> f64 {
        self.zoom.get(host).copied().unwrap_or(1.0)
    }
    pub fn set_zoom(&mut self, host: &str, z: f64) {
        if (z - 1.0).abs() < 0.001 {
            self.zoom.remove(host);
        } else {
            self.zoom.insert(host.to_string(), z);
        }
        self.save("zoom.json", &self.zoom);
    }
    pub fn save_ext_storage(&self) {
        self.save("ext-storage.json", &self.ext_storage)
    }
    pub fn save_downloads(&self) {
        self.save("downloads.json", &self.downloads)
    }

    pub fn downloading(&self) -> usize {
        self.downloads.iter().filter(|d| d.state == "downloading").count()
    }

    pub fn start_download(&mut self, url: &str, path: &std::path::Path) {
        self.downloads.push(Download {
            id: format!("{}-{}", now(), self.downloads.len()),
            url: url.into(),
            name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            path: path.to_string_lossy().into_owned(),
            ts: now(),
            size: 0,
            state: "downloading".into(),
        });
        self.save_downloads();
    }

    pub fn finish_download(&mut self, url: &str, path: Option<&std::path::Path>, ok: bool) {
        let p = path.map(|p| p.to_string_lossy().into_owned());
        let hit = self.downloads.iter_mut().rev().find(|d| {
            d.state == "downloading" && (d.url == url || p.as_deref() == Some(d.path.as_str()))
        });
        if let Some(d) = hit {
            d.state = if ok { "done" } else { "failed" }.into();
            if let Some(p) = &p {
                d.path = p.clone();
                d.name = std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            }
            d.size = fs::metadata(&d.path).map(|m| m.len()).unwrap_or(0);
        }
        self.save_downloads();
    }

    /// Adds bookmarks that are not already saved; returns how many were new.
    pub fn import_bookmarks(&mut self, items: Vec<Bookmark>) -> usize {
        let mut have: std::collections::HashSet<String> = self.bookmarks.iter().map(|b| b.url.clone()).collect();
        let mut n = 0;
        for b in items {
            if have.insert(b.url.clone()) {
                self.bookmarks.push(b);
                n += 1;
            }
        }
        if n > 0 {
            self.save_bookmarks();
        }
        n
    }

    /// Merges history entries (skipping exact duplicates), keeping the newest MAX_HISTORY overall.
    pub fn import_history(&mut self, items: Vec<HistoryItem>) -> usize {
        let have: std::collections::HashSet<(String, u64)> = self.history.iter().map(|h| (h.url.clone(), h.ts)).collect();
        let mut n = 0;
        for h in items {
            if !have.contains(&(h.url.clone(), h.ts)) {
                self.history.push(h);
                n += 1;
            }
        }
        if n > 0 {
            self.history.sort_by_key(|h| h.ts);
            if self.history.len() > MAX_HISTORY {
                self.history.drain(0..self.history.len() - MAX_HISTORY);
            }
            self.save_history();
        }
        n
    }

    pub fn add_history(&mut self, url: &str, title: &str) {
        let t = now();
        if let Some(l) = self.history.last() {
            if l.url == url && t.saturating_sub(l.ts) < 30 {
                return;
            }
        }
        self.history.push(HistoryItem { url: url.into(), title: title.into(), ts: t });
        if self.history.len() > MAX_HISTORY {
            self.history.drain(0..self.history.len() - MAX_HISTORY);
        }
        self.save_history();
    }

    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(h) = self.history.iter_mut().rev().take(5).find(|h| h.url == url) {
            h.title = title.into();
            self.save_history();
        }
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        !url.is_empty() && self.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn toggle_bookmark(&mut self, url: &str, title: &str) {
        if url.is_empty() {
            return;
        }
        if let Some(i) = self.bookmarks.iter().position(|b| b.url == url) {
            self.bookmarks.remove(i);
        } else {
            let title = if title.is_empty() { url } else { title };
            self.bookmarks.push(Bookmark { url: url.into(), title: title.into(), ts: now() });
        }
        self.save_bookmarks();
    }

    pub fn theme(&self) -> Value {
        if self.private {
            return json!({"id":"private","name":"Private","bg":"#120b1f","bar":"#1b1230","tab":"#271a45","fg":"#efe6ff","mut":"#a08fc7","line":"#35264f","accent":"#b479ff"});
        }
        self.themes
            .iter()
            .find(|t| t["id"] == self.settings.theme.as_str())
            .or_else(|| self.themes.first())
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// JavaScript for every enabled extension matching `url`, wrapped with a `wave` API bridge.
    pub fn script_for(&self, url: &str, tab: u32, token: &str) -> Option<String> {
        if self.private || !(url.starts_with("http://") || url.starts_with("https://")) || url.starts_with("http://wave.com") {
            return None;
        }
        let mut out = String::new();
        let mut bridge = false;
        for e in self.extensions.iter().filter(|e| e.enabled) {
            if !e.matches.iter().any(|m| m == "<all_urls>" || glob(m, url)) {
                continue;
            }
            if !e.css.trim().is_empty() {
                out += &format!(
                    "(function(){{var s=document.createElement('style');s.setAttribute('data-wave-ext',{});s.textContent={};(document.head||document.documentElement).appendChild(s)}})();\n",
                    serde_json::to_string(&e.id).unwrap(),
                    serde_json::to_string(&e.css).unwrap()
                );
            }
            if !e.js.trim().is_empty() {
                bridge = true;
                out += &format!(
                    "try{{(function(wave){{\n{}\n}})(__mk({},{},{}))}}catch(err){{console.error('[Wave extension: '+{}+']',err)}}\n",
                    e.js,
                    serde_json::to_string(&e.id).unwrap(),
                    serde_json::to_string(&ext_nonce(token, &e.id, tab)).unwrap(),
                    serde_json::to_string(&e.permissions).unwrap(),
                    serde_json::to_string(&e.name).unwrap()
                );
            }
        }
        if out.is_empty() {
            return None;
        }
        Some(if bridge { format!("(function(){{{BRIDGE_JS}\n{out}}})();") } else { out })
    }
}

/// Secret-derived nonce proving an API call came from the extension code we injected into this tab.
pub fn ext_nonce(token: &str, ext: &str, tab: u32) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (token, ext, tab, "wave-ext").hash(&mut h);
    let a = h.finish();
    (a, token.len(), ext, tab, token).hash(&mut h);
    format!("{a:016x}{:016x}", h.finish())
}

/// Builds the `wave` object for one extension. Pending calls are matched by id; the reply
/// function lives on a window property named after the nonce, so pages cannot guess it.
const BRIDGE_JS: &str = r#"
function __mk(id,nonce,perms){
  var pend={},n=0,key='__wave_'+nonce;
  Object.defineProperty(window,key,{value:function(rid,ok,val){var p=pend[rid];if(!p)return;delete pend[rid];ok?p.res(val):p.rej(new Error(val))},enumerable:false,configurable:true});
  function call(method,args){return new Promise(function(res,rej){var rid=++n;pend[rid]={res:res,rej:rej};
    window.ipc.postMessage(JSON.stringify({cmd:'ext',ext:id,nonce:nonce,method:method,args:args||[],rid:rid}))})}
  var has=function(p){return perms.indexOf(p)>=0};
  var api={id:id,permissions:perms.slice()};
  if(has('storage'))api.storage={
    get:function(k,d){return call('storage.get',[k]).then(function(v){return v==null?d:v})},
    set:function(k,v){return call('storage.set',[k,v])},
    remove:function(k){return call('storage.remove',[k])},
    clear:function(){return call('storage.clear')}};
  if(has('tabs'))api.tabs={open:function(u){return call('tabs.open',[u])},current:function(){return call('tabs.current')}};
  if(has('bookmarks'))api.bookmarks={add:function(o){return call('bookmarks.add',[o||{}])},list:function(){return call('bookmarks.list')}};
  if(has('history'))api.history={search:function(q,limit){return call('history.search',[q||'',limit||20])}};
  return Object.freeze(api);
}
"#;
