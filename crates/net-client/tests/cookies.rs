use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use net_client::CookieJar;
use profile_store::ProfileStore;

fn temp_profile(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vix-net-{name}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn enforces_http_only_secure_domain_path_and_samesite_across_restart() {
    let dir = temp_profile("rules");
    let now = 1_800_000_000_000_i64;

    {
        let jar = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
        assert!(jar
            .record_set_cookie_at(
                "https://exemplo.com",
                "sid=segredo; Domain=.exemplo.com; Path=/; Max-Age=3600; HttpOnly; Secure; SameSite=Lax",
                now,
            )
            .unwrap());
        assert!(!jar
            .record_set_cookie_at(
                "https://exemplo.com",
                "invasor=1; Domain=outrosite.com; Max-Age=3600",
                now,
            )
            .unwrap());
        assert!(!jar
            .record_set_cookie_at(
                "https://exemplo.com",
                "invalido=1; SameSite=None; Max-Age=3600",
                now,
            )
            .unwrap());
    }

    let reopened = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
    assert_eq!(
        reopened
            .cookie_header_at("https://exemplo.com", true, false, false, now + 1_000)
            .unwrap(),
        "sid=segredo"
    );
    assert_eq!(
        reopened
            .cookie_header_at("https://exemplo.com", false, false, false, now + 1_000)
            .unwrap(),
        ""
    );
    assert_eq!(
        reopened
            .cookie_header_at("http://exemplo.com", true, false, false, now + 1_000)
            .unwrap(),
        ""
    );
    assert_eq!(
        reopened
            .cookie_header_at("https://exemplo.com", true, true, false, now + 1_000)
            .unwrap(),
        ""
    );
    assert_eq!(
        reopened
            .cookie_header_at("https://exemplo.com", true, true, true, now + 1_000)
            .unwrap(),
        "sid=segredo"
    );

    drop(reopened);
    let _ = fs::remove_dir_all(&dir);
}
