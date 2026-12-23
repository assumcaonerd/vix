# $readme = @'

# \# Vix

# 

# Navegador headless leve em Rust focado em sessões logadas persistentes, identidade determinística por perfil e compatibilidade explícita com CDP.

# 

# O projeto prioriza estado estável por pasta de perfil, identidade fixa reutilizável e um servidor CDP nativo suficiente para conexão direta com ferramentas como o Playwright.

# 

# \## Visão geral e crates do workspace

# 

# O workspace reúne cinco crates:

# 

# \- \*\*profile-store\*\*: armazenamento de perfil em SQLite no modo WAL (`state.sqlite`), com trava exclusiva de pasta (`profile.lock`). Guarda cookies, web storage (localStorage), metadados e a identidade fixa gerada por `ensure\_identity`. Suporta importação e exportação de estado no formato JSON compatível com o storage state do Playwright.

# \- \*\*net-client\*\*: cliente HTTP/1.1 com redirecionamentos, parser de `Set-Cookie` (incluindo datas no formato RFC 7231) e aplicação das regras de cookies da RFC 6265. Aceita certificado CA customizado via `--ca-cert` para ambientes com proxy ou certificado interno.

# \- \*\*dom-runtime\*\*: contexto de página (`PageContext`) que isola cookies `HttpOnly` de `document.cookie`, persiste `localStorage` e `sessionStorage` e extrai título e texto. Oferece a feature opcional `js-v8` para motor JavaScript.

# \- \*\*cdp-server\*\*: servidor CDP sobre WebSocket nativo (RFC 6455). Expõe o endpoint `/json/version` e responde com erro explícito `-32601` (Method not found) para métodos ainda não implementados, em vez de falhar silenciosamente.

# \- \*\*cli\*\*: binário `vix` que expõe os cinco subcomandos principais e as opções de perfil, cookies de sessão e certificado.

# 

# \## Instalação

# 

# \### Binários da tag v0.1.0

# 

# Dois binários estão publicados na release \[v0.1.0](https://github.com/assumcaonerd/vix/releases/tag/v0.1.0):

# 

# \- Windows 64 bits: \[vix-windows-x86\_64.exe](https://github.com/assumcaonerd/vix/releases/download/v0.1.0/vix-windows-x86\_64.exe)

# \- Linux 64 bits com suporte a V8: \[vix-linux-x86\_64-v8](https://github.com/assumcaonerd/vix/releases/download/v0.1.0/vix-linux-x86\_64-v8)

# 

# Baixe o arquivo correspondente à sua plataforma, dê permissão de execução no Linux (`chmod +x vix-linux-x86\_64-v8`) e coloque o binário no `PATH` ou invoque-o pelo caminho completo.

# 

# \### Compilação local

# 

# Com o Rust estável instalado:

# 

# ```powershell

# cargo build --release -p cli

