#[cfg(feature = "js-v8")]
use std::sync::Once;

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
    /// Avalia JavaScript no V8 com `navigator` fixo do perfil e `document.cookie` sem `HttpOnly`.
    pub fn eval_js(&self, source: &str) -> Result<String> {
        ensure_v8();
        let identity = self.jar().store().ensure_identity()?;
        let visible_cookies = self.document_cookie()?;
        let page_title = self.title().unwrap_or_default();

        let isolate = &mut v8::Isolate::new(Default::default());
        let scope = &mut v8::HandleScope::new(isolate);
        let context = v8::Context::new(scope, Default::default());
        let scope = &mut v8::ContextScope::new(scope, context);

        let bootstrap = format!(
            "globalThis.navigator = Object.freeze({{ \
                userAgent: {:?}, \
                platform: {:?}, \
                language: {:?}, \
                languages: [{:?}], \
                hardwareConcurrency: {}, \
                deviceMemory: {} \
            }}); \
            globalThis.screen = Object.freeze({{ width: {}, height: {} }}); \
            globalThis.document = {{ title: {:?}, cookie: {:?} }};",
            identity.user_agent,
            identity.platform,
            identity.locale,
            identity.locale,
            identity.hardware_concurrency,
            identity.device_memory,
            identity.screen_width,
            identity.screen_height,
            page_title,
            visible_cookies,
        );

        let boot_src = v8::String::new(scope, &bootstrap)
            .ok_or_else(|| DomError::Net(net_client::NetError::InvalidUrl("bootstrap V8".into())))?;
        let boot_script = v8::Script::compile(scope, boot_src, None)
            .ok_or_else(|| DomError::Net(net_client::NetError::InvalidUrl("compilação bootstrap V8".into())))?;
        boot_script.run(scope);

        let code = v8::String::new(scope, source)
            .ok_or_else(|| DomError::Net(net_client::NetError::InvalidUrl("código JS inválido".into())))?;
        let script = v8::Script::compile(scope, code, None)
            .ok_or_else(|| DomError::Net(net_client::NetError::InvalidUrl("erro de sintaxe JS".into())))?;
        let value = script
            .run(scope)
            .ok_or_else(|| DomError::Net(net_client::NetError::InvalidUrl("exceção em execução JS".into())))?;

        Ok(value.to_rust_string_lossy(scope))
    }
}
