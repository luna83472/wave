//! Network-level half of the Ad Shield extension: requests to known ad and tracker domains get a
//! 403 before they leave the browser, so in-player video ads and banner iframes never load.
use crate::store::Store;
use std::sync::{Arc, Mutex};
use webview2_com::{take_pwstr, Microsoft::Web::WebView2::Win32::*, WebResourceRequestedEventHandler};
use windows::core::{Interface, HSTRING, PWSTR};
use wry::{WebView, WebViewExtWindows};

const DOMAINS: &[&str] = &[
    // general ad networks and trackers
    "doubleclick.net", "googlesyndication.com", "googleadservices.com", "adservice.google.com", "2mdn.net",
    "adnxs.com", "adsrvr.org", "taboola.com", "outbrain.com", "criteo.com", "criteo.net", "pubmatic.com",
    "rubiconproject.com", "openx.net", "casalemedia.com", "amazon-adsystem.com", "moatads.com",
    "scorecardresearch.com", "quantserve.com", "advertising.com", "yieldmo.com", "smartadserver.com",
    "adform.net", "revcontent.com", "mgid.com", "zedo.com", "media.net",
    // adult ad networks
    "trafficjunky.net", "trafficjunky.com", "exoclick.com", "exosrv.com", "exdynsrv.com", "juicyads.com",
    "magsrv.com", "adtng.com", "adsco.re", "plugrush.com", "clickadu.com", "hilltopads.net", "popads.net",
    "popcash.net", "propellerads.com", "adsterra.com", "onclickads.net", "a-ads.com", "ero-advertising.com",
    "realsrv.com", "tsyndicate.com", "trafficstars.com", "trafficfactory.biz", "tubecorporate.com",
    // anti-adblock proxy used by some adult sites to serve ads from a "clean" domain
    "flffetre.net", "bkcdn.net", "optvz.com",
];

/// First-party ad endpoints: some adult sites serve ads from their own domain, so only the path
/// gives them away (ad lookups, in-player pre-roll tracking, pop-under info).
const PATHS: &[&str] = &["/_xa/ads", "/_xa/deep_preroll", "/_xa/tj-ssp", "/_xa/tabinfo"];

/// Bait scripts that sites use to detect blockers. Letting them load avoids the "disable your
/// adblocker" mode (which swaps in proxied ads), while the real ad requests stay blocked.
const ALLOW: &[&str] = &["static.trafficjunky.com/ab/ads_test.js"];

// debug builds only: lets the end-to-end test treat a local host as an ad domain
#[cfg(debug_assertions)]
fn test_host(host: &str) -> bool {
    host == "localhost" && std::env::var_os("WAVE_ADBLOCK_TEST").is_some()
}
#[cfg(not(debug_assertions))]
fn test_host(_: &str) -> bool {
    false
}

pub fn is_blocked(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else { return false };
    if ALLOW.iter().any(|a| rest.to_ascii_lowercase().starts_with(a)) {
        return false;
    }
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or("").to_ascii_lowercase();
    let path = rest.find('/').map_or("", |i| &rest[i..]);
    PATHS.iter().any(|p| path.starts_with(p)) || test_host(&host) || DOMAINS.iter().any(|d| host.strip_suffix(d).is_some_and(|p| p.is_empty() || p.ends_with('.')))
}

fn enabled(store: &Mutex<Store>) -> bool {
    store.lock().unwrap().extensions.iter().any(|e| e.id == "ad-shield" && e.enabled)
}

/// Starts filtering this tab's requests (including those from iframes).
pub fn attach(view: &WebView, store: Arc<Mutex<Store>>) {
    unsafe {
        let wv = view.webview();
        let env = view.environment();
        let filter = HSTRING::from("*");
        // only the newer API also covers subframes, which is where most ads are loaded
        let added = match wv.cast::<ICoreWebView2_22>() {
            Ok(w) => w.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &filter,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            ),
            Err(_) => wv.AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL),
        };
        if added.is_err() {
            return;
        }
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let req = args.Request()?;
            let mut uri = PWSTR::null();
            req.Uri(&mut uri)?;
            let uri = take_pwstr(uri);
            if is_blocked(&uri) && enabled(&store) {
                let resp = env.CreateWebResourceResponse(None, 403, &HSTRING::from("Blocked"), &HSTRING::from(""))?;
                args.SetResponse(&resp)?;
            }
            Ok(())
        }));
        let mut token = Default::default();
        let _ = wv.add_WebResourceRequested(&handler, &mut token);
    }
}

#[cfg(test)]
mod tests {
    use super::is_blocked;

    #[test]
    fn blocks_listed_hosts_and_subdomains_only() {
        assert!(is_blocked("https://ads.trafficjunky.net/ads?x=1"));
        assert!(is_blocked("http://doubleclick.net/pixel"));
        assert!(is_blocked("https://a.b.exoclick.com:443/x.js"));
        assert!(!is_blocked("https://notdoubleclick.net/"), "must match whole labels, not suffixes of a name");
        assert!(!is_blocked("https://example.com/?u=doubleclick.net"), "only the host counts");
        assert!(!is_blocked("http://wave.com/newtab"));
        assert!(!is_blocked("https://static.trafficjunky.com/ab/ads_test.js"), "bait script is allowed");
        assert!(is_blocked("https://static.trafficjunky.com/other.js"));
        assert!(is_blocked("http://flffetre.net/_x/abc"));
        assert!(is_blocked("https://www.pornhub.com/_xa/ads?zone_id=1&preroll_type=json"));
        assert!(is_blocked("https://www.pornhub.com/_xa/ads_batch?ads=true"));
        assert!(is_blocked("https://www.pornhub.com/_xa/deep_preroll?e=play"));
        assert!(is_blocked("https://z6v2p9a8.bkcdn.net/library/1/x.mp4"));
        assert!(!is_blocked("https://www.pornhub.com/view_video.php?viewkey=abc"), "normal pages are untouched");
        assert!(!is_blocked("https://www.pornhub.com/_xa/other"));
        assert!(!is_blocked("about:blank"));
    }
}
