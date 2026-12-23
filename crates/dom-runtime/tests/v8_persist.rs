#![cfg(feature = "js-v8")]

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use dom_runtime::PageContext;
use net_client::CookieJar;
use profile_store::ProfileStore;

fn temp_profile(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vix-v8-{name}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn persists_js_mutations_and_keeps_profile_identity_across_restart() {
    let dir = temp_profile("persist");
    let url = "https://exemplo.com";

    let first_ua = {
        let jar = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
        jar.record_set_cookie(
            url,
            "sid=segredo; Path=/; Max-Age=3600; HttpOnly; Secure; SameSite=Lax",
        )
        .unwrap();
        let page = PageContext::new(url, "<title>App Vix</title>", jar).unwrap();
        let out = page
            .eval_js(
                "document.cookie = 'tema=escuro; Path=/; Max-Age=3600; HttpOnly; Secure'; \
                 localStorage.setItem('jwt', 'token-js-1'); \
                 navigator.userAgent + '|' + document.cookie",
            )
            .unwrap();
        assert!(out.ends_with("|tema=escuro"));
        out.split('|').next().unwrap().to_string()
    };

    let jar2 = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
    let page2 = PageContext::new(url, "<title>App Vix</title>", jar2).unwrap();
    let check = page2
        .eval_js("navigator.userAgent + '|' + localStorage.getItem('jwt') + '|' + document.cookie")
        .unwrap();
    assert_eq!(check, format!("{first_ua}|token-js-1|tema=escuro"));

    drop(page2);
    let _ = fs::remove_dir_all(&dir);
}
