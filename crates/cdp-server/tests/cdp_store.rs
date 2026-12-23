use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use cdp_server::CdpSession;
use profile_store::ProfileStore;
use serde_json::{json, Value};

fn temp_profile(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vix-cdp-{name}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn persists_cookies_via_cdp_across_restart_and_reports_unsupported_method() {
    let dir = temp_profile("session");

    {
        let mut session = CdpSession::new(ProfileStore::open(&dir, false).unwrap());
        let raw_set = session.handle_message(
            &json!({
                "id": 1,
                "method": "Storage.setCookies",
                "params": {
                    "cookies": [{
                        "name": "sid",
                        "value": "cdp-persistido",
                        "domain": "exemplo.com",
                        "path": "/",
                        "expires": 4102444800.0,
                        "httpOnly": true,
                        "secure": true,
                        "sameSite": "Lax"
                    }]
                }
            })
            .to_string(),
        );
        let reply_set: Value = serde_json::from_str(&raw_set).unwrap();
        assert!(reply_set.get("error").is_none());

        let raw_err = session.handle_message(
            &json!({ "id": 2, "method": "WebGPU.requestAdapter" }).to_string(),
        );
        let reply_err: Value = serde_json::from_str(&raw_err).unwrap();
        assert_eq!(reply_err["error"]["code"], -32601);
    }

    {
        let mut reopened = CdpSession::new(ProfileStore::open(&dir, false).unwrap());
        let raw_get = reopened.handle_message(
            &json!({ "id": 10, "method": "Network.getCookies" }).to_string(),
        );
        let reply: Value = serde_json::from_str(&raw_get).unwrap();
        assert_eq!(reply["result"]["cookies"][0]["name"], "sid");
        assert_eq!(reply["result"]["cookies"][0]["value"], "cdp-persistido");
        assert_eq!(reply["result"]["cookies"][0]["httpOnly"], true);
    }

    let _ = fs::remove_dir_all(&dir);
}
