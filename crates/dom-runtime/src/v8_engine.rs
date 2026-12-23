#[cfg(feature = "js-v8")]
use std::sync::Once;

#[cfg(feature = "js-v8")]
use serde_json::Value;

#[cfg(feature = "js-v8")]
use crate::{DomError, PageContext, Result};

#[cfg(feature = "js-v8")]
static V8_INIT: Once = Once::new();

#[cfg(feature = "js-v8")]
fn ensure_v8() {
    V8_INIT.call_once(|| {
        let platform = v8::new_default_platform(0, false).make_shared();
        v8::V8::initialize_platform(platform);
        v8::V8::initialize();
    });
}

#[cfg(feature = "js-v8")]
impl PageContext {
    /// Avalia JavaScript no V8 com `navigator` fixo do perfil e persiste
    /// mutações de `document.cookie`, `localStorage` e `sessionStorage` no `ProfileStore`.
    pub fn eval_js(&self, source: &str) -> Result<String> {
        ensure_v8();
        let identity = self.jar().store().ensure_identity()?;
        let visible_cookies = self.document_cookie()?;
        let page_title = self.title().unwrap_or_default();

        let state = self.jar().store().export_state()?;
        let mut initial_local = serde_json::Map::new();
        if let Some(origin_state) = state.origins.into_iter().find(|o| o.origin == self.origin()) {
            for entry in origin_state.local_storage {
                initial_local.insert(entry.name, Value::String(entry.value));
            }
        }
        let initial_local_json = serde_json::to_string(&initial_local).unwrap_or_else(|_| "{}".into());

        let isolate = &mut v8::Isolate::new(Default::default());
        let scope = &mut v8::HandleScope::new(isolate);
        let context = v8::Context::new(scope, Default::default());
        let scope = &mut v8::ContextScope::new(scope, context);

        let bootstrap = format!(
            "globalThis.__vixOps = []; \
            globalThis.__vixLocal = {initial_local_json}; \
            globalThis.__vixSession = {{}}; \
            globalThis.__vixCookieJar = {visible_cookies:?}; \
            globalThis.navigator = Object.freeze({{ \
                userAgent: {ua:?}, \
                platform: {platform:?}, \
                language: {locale:?}, \
                languages: [{locale:?}], \
                hardwareConcurrency: {cores}, \
                deviceMemory: {mem} \
            }}); \
            globalThis.screen = Object.freeze({{ width: {w}, height: {h} }}); \
            globalThis.document = {{ \
                title: {title:?}, \
                get cookie() {{ return globalThis.__vixCookieJar; }}, \
                set cookie(v) {{ \
                    const s = String(v); \
                    globalThis.__vixOps.push({{ kind: 'cookie', value: s }}); \
                    const pair = s.split(';')[0].trim(); \
                    if (pair) {{ \
                        globalThis.__vixCookieJar = globalThis.__vixCookieJar \
                            ? globalThis.__vixCookieJar + '; ' + pair \
                            : pair; \
                    }} \
                }} \
            }}; \
            globalThis.localStorage = {{ \
                getItem(k) {{ const key = String(k); return Object.prototype.hasOwnProperty.call(globalThis.__vixLocal, key) ? globalThis.__vixLocal[key] : null; }}, \
                setItem(k, v) {{ const key = String(k), val = String(v); globalThis.__vixLocal[key] = val; globalThis.__vixOps.push({{ kind: 'local_set', key, value: val }}); }}, \
                removeItem(k) {{ const key = String(k); delete globalThis.__vixLocal[key]; globalThis.__vixOps.push({{ kind: 'local_remove', key }}); }}, \
                clear() {{ globalThis.__vixLocal = {{}}; globalThis.__vixOps.push({{ kind: 'local_clear' }}); }} \
            }}; \
            globalThis.sessionStorage = {{ \
                getItem(k) {{ const key = String(k); return Object.prototype.hasOwnProperty.call(globalThis.__vixSession, key) ? globalThis.__vixSession[key] : null; }}, \
                setItem(k, v) {{ const key = String(k), val = String(v); globalThis.__vixSession[key] = val; globalThis.__vixOps.push({{ kind: 'session_set', key, value: val }}); }}, \
                removeItem(k) {{ const key = String(k); delete globalThis.__vixSession[key]; globalThis.__vixOps.push({{ kind: 'session_remove', key }}); }}, \
                clear() {{ globalThis.__vixSession = {{}}; globalThis.__vixOps.push({{ kind: 'session_clear' }}); }} \
            }};",
            ua = identity.user_agent,
            platform = identity.platform,
            locale = identity.locale,
            cores = identity.hardware_concurrency,
            mem = identity.device_memory,
            w = identity.screen_width,
            h = identity.screen_height,
            title = page_title,
        );

        let boot_src = v8::String::new(scope, &bootstrap)
            .ok_or_else(|| DomError::Net(net_client::NetError::InvalidUrl("bootstrap V8".into())))?;
        let boot_script = v8::Script::compile(scope, boot_src, None).ok_or_else(|| {
            DomError::Net(net_client::NetError::InvalidUrl("compilação bootstrap V8".into()))
        })?;
        boot_script.run(scope);

        let code = v8::String::new(scope, source)
            .ok_or_else(|| DomError::Net(net_client::NetError::InvalidUrl("código JS inválido".into())))?;
        let script = v8::Script::compile(scope, code, None).ok_or_else(|| {
            DomError::Net(net_client::NetError::InvalidUrl("erro de sintaxe JS".into()))
        })?;
        let value = script.run(scope).ok_or_else(|| {
            DomError::Net(net_client::NetError::InvalidUrl("exceção em execução JS".into()))
        })?;
        let output = value.to_rust_string_lossy(scope);

        let ops_src = v8::String::new(scope, "JSON.stringify(globalThis.__vixOps)").unwrap();
        let ops_script = v8::Script::compile(scope, ops_src, None).unwrap();
        if let Some(ops_val) = ops_script.run(scope) {
            let ops_json = ops_val.to_rust_string_lossy(scope);
            if let Ok(Value::Array(ops)) = serde_json::from_str::<Value>(&ops_json) {
                for op in ops {
                    match op.get("kind").and_then(Value::as_str) {
                        Some("cookie") => {
                            if let Some(raw) = op.get("value").and_then(Value::as_str) {
                                let _ = self.set_document_cookie(raw)?;
                            }
                        }
                        Some("local_set") => {
                            if let (Some(k), Some(v)) = (
                                op.get("key").and_then(Value::as_str),
                                op.get("value").and_then(Value::as_str),
                            ) {
                                self.local_storage_set(k, v)?;
                            }
                        }
                        Some("local_remove") => {
                            if let Some(k) = op.get("key").and_then(Value::as_str) {
                                self.local_storage_remove(k)?;
                            }
                        }
                        Some("local_clear") => {
                            self.jar().store().clear_storage(self.origin(), "local")?;
                        }
                        Some("session_set") => {
                            if let (Some(k), Some(v)) = (
                                op.get("key").and_then(Value::as_str),
                                op.get("value").and_then(Value::as_str),
                            ) {
                                self.session_storage_set(k, v)?;
                            }
                        }
                        Some("session_remove") => {
                            if let Some(k) = op.get("key").and_then(Value::as_str) {
                                self.jar().store().remove_storage(self.origin(), "session", k)?;
                            }
                        }
                        Some("session_clear") => {
                            self.jar().store().clear_storage(self.origin(), "session")?;
                        }
                        _ => {}
                    }
                }
            }
        }

        Ok(output)
    }
}
