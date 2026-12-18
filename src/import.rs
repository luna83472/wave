//! Import bookmarks and history from other Chromium- and Firefox-based browsers on this PC.
//! Passwords and cookies are not imported.
use crate::store::{Bookmark, HistoryItem, Store};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

const MAX_ROWS: usize = 5000;
/// Seconds between the Windows/WebKit epoch (1601) and the Unix epoch (1970).
const WEBKIT_TO_UNIX: u64 = 11_644_473_600;

#[derive(Clone)]
pub struct Source {
    /// The profile folder; used as the id so the page can only select profiles we detected.
    pub id: String,
    pub name: String,
    pub profile: String,
    pub firefox: bool,
    pub dir: PathBuf,
}

impl Source {
    pub fn has_bookmarks(&self) -> bool {
        if self.firefox { self.dir.join("places.sqlite").exists() } else { self.dir.join("Bookmarks").exists() }
    }
    pub fn has_history(&self) -> bool {
        if self.firefox { self.dir.join("places.sqlite").exists() } else { self.dir.join("History").exists() }
    }
}

fn env_dir(v: &str) -> Option<PathBuf> {
    std::env::var_os(v).map(PathBuf::from)
}

fn subdirs(p: &Path) -> Vec<PathBuf> {
    fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default()
}

/// Finds every browser profile with importable data.
pub fn detect() -> Vec<Source> {
    let (local, roaming) = (env_dir("LOCALAPPDATA"), env_dir("APPDATA"));
    let mut out: Vec<Source> = Vec::new();

    // (name, base folder, path below it, profile folder is the root itself?)
    let chromium: Vec<(&str, Option<&PathBuf>, &str, bool)> = vec![
        ("Google Chrome", local.as_ref(), "Google/Chrome/User Data", false),
        ("Microsoft Edge", local.as_ref(), "Microsoft/Edge/User Data", false),
        ("Brave", local.as_ref(), "BraveSoftware/Brave-Browser/User Data", false),
        ("Vivaldi", local.as_ref(), "Vivaldi/User Data", false),
        ("Chromium", local.as_ref(), "Chromium/User Data", false),
        ("Opera", roaming.as_ref(), "Opera Software/Opera Stable", true),
        ("Opera GX", roaming.as_ref(), "Opera Software/Opera GX Stable", true),
    ];
    for (name, base, rel, flat) in chromium {
        let Some(base) = base else { continue };
        let root = base.join(rel);
        let local_state: Value = fs::read_to_string(root.join("Local State"))
            .ok()
            .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or(Value::Null);
        let profiles: Vec<PathBuf> = if flat {
            vec![root.clone()]
        } else {
            subdirs(&root)
                .into_iter()
                .filter(|p| {
                    let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    n == "Default" || n.starts_with("Profile ")
                })
                .collect()
        };
        for dir in profiles {
            let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let profile = local_state["profile"]["info_cache"][&folder]["name"].as_str().unwrap_or(&folder).to_string();
            let s = Source { id: dir.to_string_lossy().into_owned(), name: name.into(), profile, firefox: false, dir };
            if s.has_bookmarks() || s.has_history() {
                out.push(s);
            }
        }
    }

    for (name, rel) in [
        ("Firefox", "Mozilla/Firefox/Profiles"),
        ("LibreWolf", "librewolf/Profiles"),
        ("Waterfox", "Waterfox/Profiles"),
        ("Zen", "zen/Profiles"),
    ] {
        let Some(base) = &roaming else { continue };
        for dir in subdirs(&base.join(rel)) {
            let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let profile = folder.split_once('.').map(|(_, n)| n.to_string()).unwrap_or(folder);
            let s = Source { id: dir.to_string_lossy().into_owned(), name: name.into(), profile, firefox: true, dir };
            if s.has_bookmarks() {
                out.push(s);
            }
        }
    }
    out
}

/// Imports the chosen data from one detected profile. Returns (bookmarks added, history entries added).
pub fn run(st: &mut Store, id: &str, bookmarks: bool, history: bool) -> Result<(usize, usize), String> {
    if st.private {
        return Err("Importing is not available in a private window.".into());
    }
    let src = detect().into_iter().find(|s| s.id == id).ok_or("That browser profile was not found.")?;
    let (mut nb, mut nh) = (0, 0);
    if bookmarks && src.has_bookmarks() {
        let items = if src.firefox { firefox_bookmarks(&src)? } else { chromium_bookmarks(&src)? };
        nb = st.import_bookmarks(items);
    }
    if history && src.has_history() {
        let items = if src.firefox { firefox_history(&src)? } else { chromium_history(&src)? };
        nh = st.import_history(items);
    }
    Ok((nb, nh))
}

fn is_web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// Browsers keep their databases locked while running, so read a private copy (plus the WAL file).
fn query<T>(src: &Source, db: &Path, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
    let busy = format!("Could not read {} data. Close {} and try again.", src.name, src.name);
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("wave-import-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        let name = db.file_name().ok_or("bad path")?.to_string_lossy().into_owned();
        let copy = tmp.join(&name);
        fs::copy(db, &copy).map_err(|_| busy.clone())?;
        let wal = db.with_file_name(format!("{name}-wal"));
        if wal.exists() {
            let _ = fs::copy(&wal, tmp.join(format!("{name}-wal")));
        }
        let conn = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| busy.clone())?;
        f(&conn).map_err(|_| format!("{} data is in an unexpected format.", src.name))
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

fn chromium_bookmarks(src: &Source) -> Result<Vec<Bookmark>, String> {
    let txt = fs::read_to_string(src.dir.join("Bookmarks")).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(txt.trim_start_matches('\u{feff}')).map_err(|_| "Bookmarks file is unreadable.".to_string())?;
    fn walk(n: &Value, out: &mut Vec<Bookmark>) {
        match n["type"].as_str() {
            Some("url") => {
                let url = n["url"].as_str().unwrap_or("");
                if is_web(url) {
                    let t: u64 = n["date_added"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                    out.push(Bookmark {
                        url: url.into(),
                        title: n["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(url).into(),
                        ts: (t / 1_000_000).saturating_sub(WEBKIT_TO_UNIX),
                    });
                }
            }
            _ => {
                if let Some(c) = n["children"].as_array() {
                    c.iter().for_each(|x| walk(x, out));
                }
            }
        }
    }
    let mut out = Vec::new();
    if let Some(roots) = v["roots"].as_object() {
        for r in roots.values().filter(|r| r.is_object()) {
            walk(r, &mut out);
        }
    }
    Ok(out)
}

fn chromium_history(src: &Source) -> Result<Vec<HistoryItem>, String> {
    query(src, &src.dir.join("History"), |c| {
        let mut st = c.prepare("SELECT url, title, last_visit_time FROM urls WHERE last_visit_time > 0 ORDER BY last_visit_time DESC LIMIT ?1")?;
        let rows = st.query_map([MAX_ROWS as i64], |r| {
            let (url, title, t): (String, Option<String>, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok(HistoryItem { url, title: title.unwrap_or_default(), ts: (t as u64 / 1_000_000).saturating_sub(WEBKIT_TO_UNIX) })
        })?;
        Ok(rows.flatten().filter(|h| is_web(&h.url)).collect())
    })
}

fn firefox_bookmarks(src: &Source) -> Result<Vec<Bookmark>, String> {
    query(src, &src.dir.join("places.sqlite"), |c| {
        let mut st = c.prepare("SELECT p.url, b.title, b.dateAdded FROM moz_bookmarks b JOIN moz_places p ON b.fk = p.id WHERE b.type = 1 ORDER BY b.dateAdded DESC")?;
        let rows = st.query_map([], |r| {
            let (url, title, t): (String, Option<String>, Option<i64>) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let title = title.filter(|s| !s.is_empty()).unwrap_or_else(|| url.clone());
            Ok(Bookmark { url, title, ts: t.unwrap_or(0) as u64 / 1_000_000 })
        })?;
        Ok(rows.flatten().filter(|b| is_web(&b.url)).collect())
    })
}

fn firefox_history(src: &Source) -> Result<Vec<HistoryItem>, String> {
    query(src, &src.dir.join("places.sqlite"), |c| {
        let mut st = c.prepare("SELECT url, title, last_visit_date FROM moz_places WHERE last_visit_date IS NOT NULL ORDER BY last_visit_date DESC LIMIT ?1")?;
        let rows = st.query_map([MAX_ROWS as i64], |r| {
            let (url, title, t): (String, Option<String>, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok(HistoryItem { url, title: title.unwrap_or_default(), ts: t as u64 / 1_000_000 })
        })?;
        Ok(rows.flatten().filter(|h| is_web(&h.url)).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(dir: &Path, firefox: bool) -> Source {
        Source { id: dir.to_string_lossy().into(), name: "Test".into(), profile: "p".into(), firefox, dir: dir.to_path_buf() }
    }
    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wave-test-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn chromium_bookmarks_and_history() {
        let d = tmp("chromium");
        // 13_300_000_000 seconds since 1601 = 1_655_526_400 unix.
        let bm = r#"{"roots":{"bookmark_bar":{"type":"folder","children":[
            {"type":"url","name":"Rust","url":"https://www.rust-lang.org/","date_added":"13300000000000000"},
            {"type":"folder","children":[{"type":"url","name":"Nested","url":"http://example.com/","date_added":"13300000000000000"}]},
            {"type":"url","name":"Settings","url":"chrome://settings","date_added":"1"}]},
          "other":{"type":"folder","children":[]},"sync_transaction_version":"1"}}"#;
        fs::write(d.join("Bookmarks"), bm).unwrap();
        let c = Connection::open(d.join("History")).unwrap();
        c.execute_batch("CREATE TABLE urls(id INTEGER PRIMARY KEY, url TEXT, title TEXT, last_visit_time INTEGER);
            INSERT INTO urls(url,title,last_visit_time) VALUES ('https://a.test/','A',13300000000000000),('chrome://x','X',13300000000000001),('https://b.test/',NULL,13300000100000000);").unwrap();
        drop(c);
        let s = src(&d, false);
        let b = chromium_bookmarks(&s).unwrap();
        assert_eq!(b.len(), 2, "folder nesting handled, chrome:// skipped");
        assert_eq!(b[0].title, "Rust");
        assert_eq!(b[0].ts, 1_655_526_400);
        let h = chromium_history(&s).unwrap();
        assert_eq!(h.len(), 2, "chrome:// skipped");
        assert_eq!(h[0].url, "https://b.test/", "newest first");
        assert_eq!(h[0].title, "", "NULL title becomes empty");
        assert_eq!(h[1].ts, 1_655_526_400);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn firefox_bookmarks_and_history() {
        let d = tmp("firefox");
        let c = Connection::open(d.join("places.sqlite")).unwrap();
        c.execute_batch("CREATE TABLE moz_places(id INTEGER PRIMARY KEY, url TEXT, title TEXT, last_visit_date INTEGER);
            CREATE TABLE moz_bookmarks(id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, title TEXT, dateAdded INTEGER);
            INSERT INTO moz_places VALUES (1,'https://mozilla.org/','Mozilla',1655526800000000),(2,'about:config','cfg',1655526900000000),(3,'https://seen-never.test/',NULL,NULL);
            INSERT INTO moz_bookmarks VALUES (1,1,1,'Moz',1655526800000000),(2,2,NULL,'a folder',1),(3,1,2,'config',1),(4,1,3,'',1655526000000000);").unwrap();
        drop(c);
        let s = src(&d, true);
        let b = firefox_bookmarks(&s).unwrap();
        assert_eq!(b.len(), 2, "folders and about: skipped");
        assert_eq!(b[0].ts, 1_655_526_800);
        assert_eq!(b[1].title, "https://seen-never.test/", "empty title falls back to the URL");
        let h = firefox_history(&s).unwrap();
        assert_eq!(h.len(), 1, "never-visited and about: pages skipped");
        assert_eq!(h[0].url, "https://mozilla.org/");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn unreadable_database_gives_friendly_error() {
        let d = tmp("bad");
        fs::write(d.join("History"), b"definitely not sqlite").unwrap();
        let e = chromium_history(&src(&d, false)).err().expect("should fail");
        assert!(e.contains("unexpected format") || e.contains("Close"), "{e}");
        let _ = fs::remove_dir_all(&d);
    }
}
