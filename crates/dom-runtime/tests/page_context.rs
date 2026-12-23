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
    let dir = std::env::temp_dir().join(format!("vix-dom-{name}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn isolates_httponly_and_persists_storage_across_restart() {
    let dir = temp_profile("page");
    let url = "https://exemplo.com";
    let html = "<html><head><title>Painel Vix</title><script>var s=1;</script></head><body><h1>Olá</h1><p>Logado</p></body></html>";

    {
        let jar = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
        jar.record_set_cookie(
            url,
            "sid=secreto; Path=/; Max-Age=3600; HttpOnly; Secure; SameSite=Lax",
        )
        .unwrap();

        let page = PageContext::new(url, html, jar).unwrap();
        assert_eq!(page.origin(), "https://exemplo.com");
        assert_eq!(page.title().as_deref(), Some("Painel Vix"));
        assert_eq!(page.inner_text(), "Painel Vix Olá Logado");
        assert_eq!(page.document_cookie().unwrap(), "");

        assert!(page
            .set_document_cookie("ui=escuro; Path=/; Max-Age=3600; HttpOnly; Secure")
            .unwrap());
        assert_eq!(page.document_cookie().unwrap(), "ui=escuro");
        assert_eq!(
            page.jar()
                .cookie_header(url, true, false, true)
                .unwrap(),
            "sid=secreto; ui=escuro"
        );

        page.local_storage_set("token", "jwt-999").unwrap();
    }

    let reopened_jar = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
    let reopened = PageContext::new(url, html, reopened_jar).unwrap();
    assert_eq!(
        reopened.local_storage_get("token").unwrap().as_deref(),
        Some("jwt-999")
    );
    assert_eq!(reopened.document_cookie().unwrap(), "ui=escuro");

    drop(reopened);
    let _ = fs::remove_dir_all(&dir);
}
