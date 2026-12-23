# Vix

Navegador headless leve em Rust focado em sessoes logadas persistentes, identidade deterministica por perfil e compatibilidade explicita com CDP.

## Crates do workspace

- crates/profile-store: trava profile.lock, SQLite em modo WAL (state.sqlite), cookies, web_storage, identidade fixa (ensure_identity) e importacao/exportacao --state.
- crates/net-client: parser de Set-Cookie (incluindo Expires RFC 7231), regras RFC 6265, cliente HTTP/1.1 com redirecionamentos e HTTPS com --ca-cert opcional.
- crates/dom-runtime: PageContext com isolamento de HttpOnly em document.cookie, persistencia de localStorage/sessionStorage e extracao de title e texto.
- crates/cdp-server: endpoint /json/version e servidor WebSocket RFC 6455 nativo com erro -32601 explicito para metodos ainda nao suportados.
- crates/cli: binario vix (get, post, identity, state e serve).
