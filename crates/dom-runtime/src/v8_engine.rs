#[cfg(feature = "js-v8")]
use std::collections::HashMap;
#[cfg(feature = "js-v8")]
use std::sync::Once;
#[cfg(feature = "js-v8")]
use net_client::CookieJar;
#[cfg(feature = "js-v8")]
use std::cell::RefCell;

#[cfg(feature = "js-v8")]
use serde_json::Value;

#[cfg(feature = "js-v8")]
use crate::{DomError, PageContext, Result};

#[cfg(feature = "js-v8")]
use net_client::http::{request_https_with_ca_headers, request_with_redirects_headers};

#[cfg(feature = "js-v8")]
static V8_INIT: Once = Once::new();

#[cfg(feature = "js-v8")]
thread_local! {
    static V8_ISOLATE: RefCell<Option<v8::OwnedIsolate>> = RefCell::new(None);
    static CURRENT_FETCH: RefCell<Option<(String, *const CookieJar)>> = RefCell::new(None);
}

#[cfg(feature = "js-v8")]
fn ensure_v8() {
    V8_INIT.call_once(|| {
        let platform = v8::new_default_platform(0, false).make_shared();
        v8::V8::initialize_platform(platform);
        v8::V8::initialize();
    });
}

#[cfg(feature = "js-v8")]
fn resolve_url(base: &str, relative: &str) -> String {
    if relative.starts_with("http://") || relative.starts_with("https://") {
        return relative.to_string();
    }
    if let Some((scheme, rest)) = base.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        if relative.starts_with('/') {
            format!("{scheme}://{authority}{relative}")
        } else {
            format!("{scheme}://{authority}/{relative}")
        }
    } else {
        relative.to_string()
    }
}

#[cfg(feature = "js-v8")]
fn parse_headers_json(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                map.insert(k.to_ascii_lowercase(), s.to_string());
            }
        }
    }
    map
}

#[cfg(feature = "js-v8")]
fn native_fetch_callback(
    scope: &mut v8::HandleScope,
    args: v8::FunctionCallbackArguments,
    mut rv: v8::ReturnValue,
) {
    let url = args.get(0).to_rust_string_lossy(scope);
    let method = args.get(1).to_rust_string_lossy(scope);
    let body = args.get(2).to_rust_string_lossy(scope);
    let headers_json = args.get(3).to_rust_string_lossy(scope);

    let mut headers = parse_headers_json(&headers_json);
    let content_type = headers.get("content-type").cloned();

    let (base_url, jar_ptr) = CURRENT_FETCH.with(|c| {
        c.borrow().as_ref().map(|(b, p)| (b.clone(), *p)).unwrap_or_default()
    });

    let abs_url = resolve_url(&base_url, &url);

    let result_obj = v8::Object::new(scope);
    let status_key = v8::String::new(scope, "status").unwrap();
    let body_key = v8::String::new(scope, "body").unwrap();
    let ok_key = v8::String::new(scope, "ok").unwrap();
    let headers_key = v8::String::new(scope, "headers").unwrap();

    let (status, body_text, ok, resp_headers) = if jar_ptr.is_null() {
        (0u16, String::new(), false, Vec::new())
    } else {
        let jar = unsafe { &*jar_ptr };

        // Injeta Client Hints do perfil se o chamador não os enviou
        if let Ok(identity) = jar.store().ensure_identity() {
            for (k, v) in identity.client_hints() {
                headers.entry(k.to_ascii_lowercase()).or_insert(v);
            }
        }

        let extra = if headers.is_empty() { None } else { Some(&headers) };
        let resp = if abs_url.to_ascii_lowercase().starts_with("https://") {
            request_https_with_ca_headers(jar, &method, &abs_url, Some(&body), content_type.as_deref(), extra, None)
        } else {
            request_with_redirects_headers(jar, &method, &abs_url, Some(&body), content_type.as_deref(), extra, 5)
        };
        match resp {
            Ok(r) => {
                let ok = r.status >= 200 && r.status < 300;
                (r.status, r.body, ok, r.headers)
            }
            Err(_) => (0, String::new(), false, Vec::new()),
        }
    };

    let status_val = v8::Number::new(scope, status as f64); result_obj.set(scope, status_key.into(), status_val.into());
    let body_val = v8::String::new(scope, &body_text).unwrap(); result_obj.set(scope, body_key.into(), body_val.into());
    let ok_val = v8::Boolean::new(scope, ok); result_obj.set(scope, ok_key.into(), ok_val.into());

    let headers_obj = v8::Object::new(scope);
    for (k, v) in &resp_headers {
        if let (Some(key), Some(val)) = (
            v8::String::new(scope, k),
            v8::String::new(scope, v),
        ) {
            headers_obj.set(scope, key.into(), val.into());
        }
    }
    let get_src = v8::String::new(scope, "(function(name) { return this[name.toLowerCase()] || this[name] || null; })").unwrap();
    if let Some(get_fn) = v8::Script::compile(scope, get_src, None).and_then(|s| s.run(scope)) {
        if let Some(get_key) = v8::String::new(scope, "get") {
            headers_obj.set(scope, get_key.into(), get_fn);
        }
    }
    result_obj.set(scope, headers_key.into(), headers_obj.into());

    let resolver = v8::PromiseResolver::new(scope).unwrap();
    let promise = resolver.get_promise(scope);
    resolver.resolve(scope, result_obj.into());
    rv.set(promise.into());
}

#[cfg(feature = "js-v8")]
impl PageContext {
    /// Avalia JavaScript no V8. `fetch()` executa a requisição real usando o CookieJar
    /// do perfil, aceita `init.headers` arbitrários e devolve status, body e headers reais.
    /// Client Hints (sec-ch-ua) são enviados automaticamente a partir da identidade do perfil.
    pub fn eval_js(&self, source: &str) -> Result<String> {
        ensure_v8();
        let identity = self.jar().store().ensure_identity()?;
        let visible_cookies = self.document_cookie()?;
        let page_title = self.title().unwrap_or_default();
        let page_url = self.url().to_string();

        let state = self.jar().store().export_state()?;
        let mut initial_local = serde_json::Map::new();
        if let Some(origin_state) = state.origins.into_iter().find(|o| o.origin == self.origin()) {
            for entry in origin_state.local_storage {
                initial_local.insert(entry.name, Value::String(entry.value));
            }
        }
        let initial_local_json = serde_json::to_string(&initial_local).unwrap_or_else(|_| "{}".into());

        CURRENT_FETCH.with(|c| {
            *c.borrow_mut() = Some((page_url.clone(), self.jar() as *const CookieJar));
        });

        V8_ISOLATE.with(|slot| { let mut borrow = slot.borrow_mut(); if borrow.is_none() { *borrow = Some(v8::Isolate::new(Default::default())); } let isolate = borrow.as_mut().unwrap(); let res = (|| -> Result<String> {
        let scope = &mut v8::HandleScope::new(isolate);
        let context = v8::Context::new(scope, Default::default());
        let scope = &mut v8::ContextScope::new(scope, context);

        let fetch_tmpl = v8::FunctionTemplate::new(scope, native_fetch_callback);
        let fetch_fn = fetch_tmpl.get_function(scope).unwrap();
        let global = context.global(scope);
        let key = v8::String::new(scope, "__vixNativeFetch").unwrap();
        global.set(scope, key.into(), fetch_fn.into());

        let bootstrap = format!(
            "globalThis.Headers = class Headers {{ constructor(init) {{ this._m = {{}}; if (!init) return; if (init instanceof Headers) {{ Object.assign(this._m, init._m); }} else if (Array.isArray(init)) {{ for (const [k, v] of init) this.set(k, v); }} else if (typeof init === 'object') {{ for (const k of Object.keys(init)) this.set(k, init[k]); }} }} set(k, v) {{ this._m[String(k).toLowerCase()] = String(v); }} get(k) {{ const key = String(k).toLowerCase(); return Object.prototype.hasOwnProperty.call(this._m, key) ? this._m[key] : null; }} has(k) {{ return Object.prototype.hasOwnProperty.call(this._m, String(k).toLowerCase()); }} entries() {{ return Object.entries(this._m); }} [Symbol.iterator]() {{ return Object.entries(this._m)[Symbol.iterator](); }} }}; function __vixMakeEl(tag) {{ return {{ tagName: String(tag || 'div').toUpperCase(), id: '', className: '', attrs: {{}}, children: [], textContent: '', setAttribute(k, v) {{ const lk = String(k).toLowerCase(); this.attrs[lk] = String(v); if (lk === 'id') this.id = String(v); if (lk === 'class') this.className = String(v); }}, getAttribute(k) {{ const lk = String(k).toLowerCase(); return Object.prototype.hasOwnProperty.call(this.attrs, lk) ? this.attrs[lk] : null; }}, appendChild(ch) {{ if (ch) {{ this.children.push(ch); if (globalThis.__vixNotifyMutation) globalThis.__vixNotifyMutation(this, 'childList'); }} return ch; }}, removeChild(ch) {{ const i = this.children.indexOf(ch); if (i >= 0) {{ this.children.splice(i, 1); if (globalThis.__vixNotifyMutation) globalThis.__vixNotifyMutation(this, 'childList'); }} return ch; }}, _listeners: {{}}, addEventListener(ev, fn) {{ if (typeof fn !== 'function') return; const k = String(ev); if (!this._listeners[k]) this._listeners[k] = []; this._listeners[k].push(fn); }}, removeEventListener(ev, fn) {{ const k = String(ev); if (!this._listeners[k]) return; this._listeners[k] = this._listeners[k].filter((f) => f !== fn); }}, dispatchEvent(ev) {{ const k = typeof ev === 'string' ? ev : String((ev && ev.type) || ''); const list = this._listeners[k] || []; for (const fn of list.slice()) fn.call(this, typeof ev === 'string' ? {{ type: k, target: this }} : ev); return true; }}, get innerHTML() {{ return this._html !== undefined ? this._html : this.textContent; }}, set innerHTML(v) {{ const raw = String(v || ''); this._html = raw; this.textContent = raw.replace(/<[^>]+>/g, ' ').replace(/\\s+/g, ' ').trim(); }}, querySelector(sel) {{ return this.querySelectorAll(sel)[0] || null; }}, querySelectorAll(sel) {{ const parts = String(sel || '').trim().split(/\\s+/).filter(Boolean); if (!parts.length) return []; const last = parts[parts.length - 1]; const out = []; const matchOne = (el, tok) => {{ let rest = tok; let tag = ''; const firstSep = rest.search(/[#.]/); if (firstSep === -1) {{ tag = rest; rest = ''; }} else if (firstSep > 0) {{ tag = rest.slice(0, firstSep); rest = rest.slice(firstSep); }} if (tag && el.tagName.toLowerCase() !== tag.toLowerCase()) return false; const tokens = rest.match(/[#.][^#.]+/g) || []; for (const t of tokens) {{ if (t[0] === '#' && el.id !== t.slice(1)) return false; if (t[0] === '.' && !el.className.split(/\\s+/).includes(t.slice(1))) return false; }} return true; }}; const walk = (node) => {{ for (const c of node.children || []) {{ if (c && c.tagName) {{ if (matchOne(c, last)) out.push(c); walk(c); }} }} }}; walk(this); return out; }} }}; }} const __vixDocEl = __vixMakeEl('html'); const __vixHead = __vixMakeEl('head'); const __vixBody = __vixMakeEl('body'); __vixDocEl.appendChild(__vixHead); __vixDocEl.appendChild(__vixBody); globalThis.__vixTimers = []; globalThis.__vixNextTimer = 1; globalThis.__vixMicrotasks = []; globalThis.__vixObservers = []; globalThis.queueMicrotask = function(fn) {{ if (typeof fn === 'function') globalThis.__vixMicrotasks.push(fn); }}; globalThis.setTimeout = function(fn, delay) {{ const id = globalThis.__vixNextTimer++; const ms = Math.max(0, Number(delay) || 0); if (typeof fn === 'function') globalThis.__vixTimers.push({{ id: id, delay: ms, fn: fn, args: Array.prototype.slice.call(arguments, 2) }}); return id; }}; globalThis.clearTimeout = function(id) {{ globalThis.__vixTimers = globalThis.__vixTimers.filter((t) => t.id !== id); }}; globalThis.__vixNotifyMutation = function(target, type) {{ for (const obs of globalThis.__vixObservers) {{ if (!obs.active) continue; if (obs.target === target || obs.subtree) {{ obs.records.push({{ type: type, target: target }}); if (!obs.scheduled) {{ obs.scheduled = true; globalThis.queueMicrotask(function() {{ obs.scheduled = false; const batch = obs.records.splice(0, obs.records.length); if (batch.length) obs.cb(batch, obs); }}); }} }} }} }}; globalThis.MutationObserver = class MutationObserver {{ constructor(cb) {{ this.cb = cb; this.active = false; this.target = null; this.subtree = false; this.records = []; this.scheduled = false; globalThis.__vixObservers.push(this); }} observe(target, opts) {{ this.target = target; this.subtree = Boolean(opts && opts.subtree); this.active = true; }} disconnect() {{ this.active = false; this.records = []; }} takeRecords() {{ return this.records.splice(0, this.records.length); }} }}; globalThis.__vixDrain = function(budgetMs) {{ const limit = Math.min(2000, Math.max(0, Number(budgetMs) || 2000)); const start = Date.now(); let elapsed = 0; while (elapsed <= limit) {{ while (globalThis.__vixMicrotasks.length > 0 && (Date.now() - start) <= limit) {{ const task = globalThis.__vixMicrotasks.shift(); task(); }} if (globalThis.__vixTimers.length === 0) break; globalThis.__vixTimers.sort((a, b) => a.delay - b.delay); const next = globalThis.__vixTimers.shift(); if (elapsed + next.delay > limit) break; elapsed += next.delay; next.fn.apply(null, next.args || []); }} }}; globalThis.__vixOps = []; \
            globalThis.__vixLocal = {initial_local_json}; \
            globalThis.__vixSession = {{}}; \
            globalThis.__vixCookieJar = {visible_cookies:?}; \
            globalThis.navigator = Object.freeze({{ \
                userAgent: {ua:?}, \
                platform: {platform:?}, \
                language: {locale:?}, \
                languages: [{locale:?}, 'en-US', 'en'], \
                hardwareConcurrency: {cores}, \
                deviceMemory: {mem}, \
                webdriver: false, \
                maxTouchPoints: 0, \
                vendor: 'Google Inc.', \
                appVersion: {app_version:?} \
            }}); \
            globalThis.screen = Object.freeze({{ \
                width: {w}, \
                height: {h}, \
                availWidth: {w}, \
                availHeight: {h} - 40, \
                colorDepth: 24, \
                pixelDepth: 24 \
            }}); \
            globalThis.document = {{ \
                title: {title:?}, documentElement: __vixDocEl, head: __vixHead, body: __vixBody, createElement(tag) {{ return __vixMakeEl(tag); }}, createTextNode(t) {{ return {{ nodeType: 3, textContent: String(t) }}; }}, getElementById(id) {{ return __vixDocEl.querySelector('#' + id); }}, querySelector(sel) {{ return __vixDocEl.querySelector(sel); }}, querySelectorAll(sel) {{ return __vixDocEl.querySelectorAll(sel); }}, addEventListener(ev, fn) {{ return __vixDocEl.addEventListener(ev, fn); }}, removeEventListener(ev, fn) {{ return __vixDocEl.removeEventListener(ev, fn); }}, dispatchEvent(ev) {{ return __vixDocEl.dispatchEvent(ev); }}, \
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
            }}; \
            globalThis.fetch = function(input, init) {{ \
                const url = String(input); \
                const method = (init && init.method) ? String(init.method).toUpperCase() : 'GET'; \
                const body = (init && init.body) ? String(init.body) : ''; \
                let headers = {{}}; \
                if (init && init.headers) {{ \
                    if (init.headers instanceof Headers) {{ \
                        init.headers.forEach((v, k) => {{ headers[k] = v; }}); \
                    }} else if (Array.isArray(init.headers)) {{ \
                        init.headers.forEach(([k, v]) => {{ headers[k] = v; }}); \
                    }} else {{ \
                        headers = init.headers; \
                    }} \
                }} \
                const headersJson = JSON.stringify(headers); \
                return globalThis.__vixNativeFetch(url, method, body, headersJson).then(function(res) {{ \
                    return {{
                        status: res.status || 0, \
                        ok: !!res.ok, \
                        headers: res.headers || {{}}, \
                        text: function() {{ return Promise.resolve(res.body || ''); }}, \
                        json: function() {{ try {{ return Promise.resolve(JSON.parse(res.body || 'null')); }} catch(e) {{ return Promise.resolve(null); }} }} \
                    }}; \
                }}); \
            }};",
            ua = identity.user_agent, app_version = identity.user_agent.strip_prefix("Mozilla/").unwrap_or(&identity.user_agent),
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
        scope.perform_microtask_checkpoint(); let resolved_value = if value.is_promise() {
            scope.perform_microtask_checkpoint();
            if let Ok(promise) = v8::Local::<v8::Promise>::try_from(value) {
                match promise.state() {
                    v8::PromiseState::Fulfilled | v8::PromiseState::Rejected => {
                        promise.result(scope)
                    }
                    v8::PromiseState::Pending => value,
                }
            } else {
                value
            }
        } else {
            value
        };
        let output = resolved_value.to_rust_string_lossy(scope);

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

        CURRENT_FETCH.with(|c| *c.borrow_mut() = None);

        Ok(output) })(); res })
    }
}

#[cfg(feature = "js-v8")]
impl PageContext {
    pub fn run_document_scripts(&self, html: &str) -> Result<String> {
        let tree = crate::dom_tree::DomTree::from_html(html);
        let mut combined = String::new();
        let mut extra = HashMap::new();
        if let Ok(identity) = self.jar().store().ensure_identity() {
            for (k, v) in identity.client_hints() {
                extra.insert(k.to_ascii_lowercase(), v);
            }
        }
        let extra_ref = if extra.is_empty() { None } else { Some(&extra) };

        for entry in tree.collect_scripts() {
            match entry {
                crate::dom_tree::ScriptEntry::Inline(code) => {
                    combined.push_str(&code);
                    combined.push('\n');
                }
                crate::dom_tree::ScriptEntry::External(src) => {
                    let abs = resolve_url(self.url(), &src);
                    let resp = if abs.to_ascii_lowercase().starts_with("https://") {
                        request_https_with_ca_headers(self.jar(), "GET", &abs, None, None, extra_ref, None)
                    } else {
                        request_with_redirects_headers(self.jar(), "GET", &abs, None, None, extra_ref, 5)
                    };
                    if let Ok(r) = resp {
                        if r.status >= 200 && r.status < 300 {
                            combined.push_str(&r.body);
                            combined.push('\n');
                        }
                    }
                }
            }
        }
        combined.push_str("document.dispatchEvent('DOMContentLoaded'); document.dispatchEvent('load'); globalThis.__vixDrain(2000); document.body.textContent || ''");
        self.eval_js(&combined)
    }
}