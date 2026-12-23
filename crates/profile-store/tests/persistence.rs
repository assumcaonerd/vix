use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use profile_store::{Cookie, ProfileStore, StoreError};

fn temp_profile(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vix-test-{name}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn persists_cookies_storage_and_identity_across_restart() {
    let dir = temp_profile("restart");

    {
        let store = ProfileStore::open(&dir, false).expect("abre perfil");
        store.set_meta("fingerprint_seed", "seed-fixa-123").unwrap();
        store
            .upsert_cookie(&Cookie {
                name: "sid".into(),
                value: "token-persistente".into(),
                domain: "Exemplo.COM".into(),
                path: "/".into(),
                expires: Some(4_102_444_800_000),
                http_only: true,
                secure: true,
                same_site: "Lax".into(),
                partition_key: String::new(),
            })
            .unwrap();
        store
            .upsert_cookie(&Cookie {
                name: "tmp".into(),
                value: "so-sessao".into(),
                domain: "exemplo.com".into(),
                path: "/".into(),
                expires: None,
                http_only: false,
                secure: true,
                same_site: "Lax".into(),
                partition_key: String::new(),
            })
            .unwrap();
        store
            .set_storage("https://exemplo.com", "local", "jwt", "abc.def.ghi")
            .unwrap();
    }

    let reopened = ProfileStore::open(&dir, false).expect("reabre perfil");
    assert_eq!(
        reopened.get_meta("fingerprint_seed").unwrap().as_deref(),
        Some("seed-fixa-123")
    );

    let state = reopened.export_state().unwrap();
    assert_eq!(state.cookies.len(), 1);
    assert_eq!(state.cookies[0].name, "sid");
    assert_eq!(state.cookies[0].domain, "exemplo.com");
    assert!(state.cookies[0].http_only);
    assert_eq!(state.origins.len(), 1);
    assert_eq!(state.origins[0].local_storage[0].value, "abc.def.ghi");

    drop(reopened);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn keeps_session_cookies_when_flag_enabled() {
    let dir = temp_profile("session-flag");

    {
        let store = ProfileStore::open(&dir, true).unwrap();
        store
            .upsert_cookie(&Cookie {
                name: "tmp".into(),
                value: "mantido".into(),
                domain: "exemplo.com".into(),
                path: "/".into(),
                expires: None,
                http_only: true,
                secure: false,
                same_site: "Lax".into(),
                partition_key: String::new(),
            })
            .unwrap();
    }

    let reopened = ProfileStore::open(&dir, true).unwrap();
    let state = reopened.export_state().unwrap();
    assert_eq!(state.cookies.len(), 1);
    assert_eq!(state.cookies[0].value, "mantido");

    drop(reopened);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn blocks_concurrent_open_with_profile_lock() {
    let dir = temp_profile("lock");

    let first = ProfileStore::open(&dir, false).expect("primeira instância");
    let second = ProfileStore::open(&dir, false);
    assert!(matches!(second, Err(StoreError::Locked(_))));

    drop(first);
    let third = ProfileStore::open(&dir, false);
    assert!(third.is_ok());

    drop(third);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn roundtrips_playwright_storage_state_json() {
    let dir_a = temp_profile("json-a");
    let dir_b = temp_profile("json-b");

    let store_a = ProfileStore::open(&dir_a, false).unwrap();
    store_a
        .upsert_cookie(&Cookie {
            name: "auth".into(),
            value: "ok".into(),
            domain: "app.local".into(),
            path: "/".into(),
            expires: Some(4_102_444_800_000),
            http_only: true,
            secure: true,
            same_site: "Strict".into(),
            partition_key: String::new(),
        })
        .unwrap();
    store_a
        .set_storage("https://app.local", "local", "theme", "dark")
        .unwrap();

    let json = serde_json::to_string_pretty(&store_a.export_state().unwrap()).unwrap();
    let parsed = serde_json::from_str(&json).unwrap();

    let store_b = ProfileStore::open(&dir_b, false).unwrap();
    store_b.import_state(&parsed).unwrap();
    assert_eq!(store_b.export_state().unwrap(), store_a.export_state().unwrap());

    drop(store_a);
    drop(store_b);
    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}
