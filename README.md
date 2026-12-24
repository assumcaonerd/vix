# Vix

[![CI](https://github.com/assumcaonerd/vix/actions/workflows/ci.yml/badge.svg)](https://github.com/assumcaonerd/vix/actions/workflows/ci.yml)

Navegador headless leve em Rust focado em sessões logadas persistentes, identidade determinística por perfil e compatibilidade explícita com CDP.

O projeto prioriza estado estável por pasta de perfil, identidade fixa reutilizável e um servidor CDP nativo suficiente para conexão direta com ferramentas como o Playwright.


## Para iniciantes

### O que é o Vix, em uma frase
O Vix é um programinha que entra em sites no seu lugar, guarda o seu login e devolve só o texto limpo da página para o Claude. Assim o Claude gasta muito menos tokens (e fica mais barato/rápido).

### Por que isso importa
Quando você manda um site inteiro para o Claude, ele recebe menus, anúncios, scripts, rodapé, etc. Isso gasta milhares de tokens à toa.  
O Vix tira tudo isso e manda só o conteúdo principal.

### Como instalar (Windows — o mais fácil)

1. Baixe o repositório (ou só o arquivo `install.ps1`)
2. Abra o PowerShell na pasta
3. Cole este comando e aperte Enter:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

Pronto. Ele baixa o programa, cria uma pasta de perfil e já registra no Claude Desktop.

### Como usar depois de instalar

1. Feche e abra o Claude Desktop de novo
2. Peça normalmente, por exemplo:

> “Use o Vix para pegar o texto principal de https://news.ycombinator.com”

O Claude vai chamar o Vix sozinho e receber só o texto limpo.

### O que o Vix guarda para você
- Cookies de login (para você não precisar logar toda vez)
- Uma “identidade” estável (como se fosse sempre o mesmo navegador)
- Tudo fica numa pasta sua (`perfil`), então é privado

### Resumo rápido

| Você quer… | O que fazer |
|------------|-------------|
| Instalar | Rodar o `install.ps1` |
| Usar no Claude | Pedir “use o Vix para pegar o texto de [link]” |
| Economizar tokens | O Vix já faz isso automaticamente |
| Manter login | Usar sempre a mesma pasta de perfil |

---


## Instalacao em 1 comando (Claude Desktop e Claude Code)

No Windows (PowerShell, sem administrador), baixe e execute install.ps1 para instalar vix.exe e registrar o servidor MCP automaticamente:

    powershell -ExecutionPolicy Bypass -File .\install.ps1

No Linux x86_64, execute install.sh para baixar vix-linux-x86_64-v8 (com V8) e registrar no Claude Code:

    bash ./install.sh

Para reforcar o uso economico de tokens nas instrucoes do projeto, copie examples/CLAUDE.md para a raiz do seu repositorio. Se voce baixou o ZIP e quer pedir para o proprio Claude instalar, aponte ele para INSTALL_FOR_CLAUDE.md.
## Visão geral e crates do workspace

O workspace reúne cinco crates:

- **profile-store**: armazenamento de perfil em SQLite no modo WAL (`state.sqlite`), com trava exclusiva de pasta (`profile.lock`). Guarda cookies, web storage (localStorage), metadados e a identidade fixa gerada por `ensure_identity`. Suporta importação e exportação de estado no formato JSON compatível com o storage state do Playwright.
- **net-client**: cliente HTTP/1.1 com redirecionamentos, parser de `Set-Cookie` (incluindo datas no formato RFC 7231) e aplicação das regras de cookies da RFC 6265. Aceita certificado CA customizado via `--ca-cert` para ambientes com proxy ou certificado interno.
- **dom-runtime**: contexto de página (`PageContext`) que isola cookies `HttpOnly` de `document.cookie`, persiste `localStorage` e `sessionStorage` e extrai título e texto. Oferece a feature opcional `js-v8` para motor JavaScript.
- **cdp-server**: servidor CDP sobre WebSocket nativo (RFC 6455). Expõe o endpoint `/json/version` e responde com erro explícito `-32601` (Method not found) para métodos ainda não implementados, em vez de falhar silenciosamente.
- **cli**: binário `vix` que expõe os oito subcomandos principais e as opções de perfil, cookies de sessão e certificado.

## Instalação

### Binários da tag v0.8.0

Dois binários estão publicados na release [v0.8.0](https://github.com/assumcaonerd/vix/releases/tag/v0.8.0):

- Windows 64 bits: [vix-windows-x86_64.exe](https://github.com/assumcaonerd/vix/releases/download/v0.8.0/vix-windows-x86_64.exe)
- Linux 64 bits com suporte a V8: [vix-linux-x86_64-v8](https://github.com/assumcaonerd/vix/releases/download/v0.8.0/vix-linux-x86_64-v8)

Baixe o arquivo correspondente à sua plataforma, dê permissão de execução no Linux (`chmod +x vix-linux-x86_64-v8`) e coloque o binário no `PATH` ou invoque-o pelo caminho completo.

### Compilação local

Com o Rust estável instalado:

```powershell
cargo build --release -p cli
```

O binário fica em `target/release/vix` (ou `vix.exe` no Windows).

Para incluir o motor V8:

```powershell
cargo build --release -p cli --features js-v8
```

## Uso diário

Todas as operações usam a mesma pasta de perfil. As opções globais são:

- `--profile <pasta>` (obrigatória): diretório do perfil (cria se não existir).
- `--keep-session-cookies`: preserva cookies de sessão (sem data de expiração). Sem essa flag eles são removidos ao abrir o perfil.
- `--ca-cert <ca.pem>`: certificado CA customizado para HTTPS.
- `--import-state <arq.json>`: importa cookies e storage a partir de um JSON de estado.
- `--export-state <arq.json>`: exporta o estado atual para JSON após o comando.

### Subcomandos

**get** — consulta GET:

```powershell
vix --profile .\perfil get https://exemplo.com/api/dados
```

**post** — envio POST (corpo e content-type opcionais):

```powershell
vix --profile .\perfil post https://exemplo.com/login "user=ana&pass=segredo" "application/x-www-form-urlencoded"
```

**identity** — lê a identidade fixa do perfil (fingerprint seed, user-agent, plataforma, timezone, locale, hardwareConcurrency, deviceMemory e tela):

```powershell
vix --profile .\perfil identity
```

**state** — exporta o estado atual (cookies + localStorage) em JSON:

```powershell
vix --profile .\perfil state
```

Ou grave direto em arquivo:

```powershell
vix --profile .\perfil --export-state estado.json state
```

**serve** — sobe o servidor CDP na porta 9222 (padrão) e fica em execução:

```powershell
vix --profile .\perfil serve
```

Porta diferente:

```powershell
vix --profile .\perfil serve --port 9333
```

Com preservação de cookies de sessão e CA customizado:

```powershell
vix --profile .\perfil --keep-session-cookies --ca-cert ca.pem serve
```

O servidor escuta em `ws://127.0.0.1:9222/devtools/browser` (ou a porta escolhida).


## Uso com Claude (MCP e economia de tokens)

Para evitar enviar HTML bruto, menus, CSS e scripts no contexto de agentes como Claude Desktop e Claude Code, use o subcomando text ou conecte o servidor MCP local sobre stdio:

    vix --profile .\perfil text https://example.com --max-chars 4000 --selector main
    vix --profile .\perfil mcp
    vix --profile .\perfil links https://example.com --max-links 20 --selector main

O servidor MCP expoe quatro ferramentas sobre o mesmo perfil persistente:

- **vix_fetch_text**: busca uma URL e devolve apenas titulo e texto visivel truncado em max_chars (padrao 8000), aceitando selector opcional por tag (ex.: main ou article).
- **vix_links**: lista apenas texto ancora e URL absoluta (padrao 40 links, com selector opcional) para escolher qual pagina abrir sem gastar tokens com o texto completo.
- **vix_post**: envia POST mantendo cookies de login no perfil e devolve status + texto limpo truncado, tambem com selector opcional.
- **vix_state**: lista cookies e origens de localStorage salvos no perfil.

Copie o modelo pronto em examples/mcp_config.json para .mcp.json (Claude Code) ou %APPDATA%\Claude\claude_desktop_config.json (Claude Desktop), ajustando o caminho do binario e da pasta --profile.

Para usar no Claude online (claude.ai), voce pode copiar o texto limpo para a area de transferencia (vix text <url> --selector main | clip) ou subir o servidor MCP sobre HTTP protegido por VIX_MCP_TOKEN atras de um tunel HTTPS:

    $env:VIX_MCP_TOKEN = "troque-este-token"
    vix --profile .\perfil mcp --http --port 8787
## Integração em Python com Playwright

O repositório já inclui o exemplo em `examples/playwright_cdp.py`. Ele conecta ao Vix via CDP na porta 9222, adiciona um cookie e confirma a persistência no perfil.

Passos:

1. Inicie o servidor em um terminal:

```powershell
vix --profile .\perfil serve
```

2. Em outro terminal, rode o exemplo (é necessário ter o Playwright instalado: `pip install playwright`):

```powershell
python examples/playwright_cdp.py
```

O script conecta em `http://127.0.0.1:9222`, obtém o contexto existente e adiciona cookies que passam a fazer parte do perfil persistente.

## Uso opcional do motor V8

A feature `js-v8` habilita um motor JavaScript (V8) no contexto de página. Com ela, `document.cookie`, `localStorage`, `sessionStorage` e chamadas `fetch()` compartilham a mesma sessão persistente do perfil (cookies enviados e recebidos seguem as regras do CookieJar).

O `fetch` devolve uma Promise com `status`, `ok`, `headers`, `text()` e `json()`. Aceita `init.headers` (objeto simples, array de pares ou Headers). A persistência de cookies continua sendo aplicada automaticamente.

### Exemplo de `fetch`

```javascript
// Exemplo de código que pode ser avaliado no contexto de página com js-v8
const res = await fetch("https://exemplo.com/api/dados", {
  method: "POST",
  headers: {
    "Content-Type": "application/json",
    "Authorization": "Bearer token123"
  },
  body: JSON.stringify({ ok: true })
});
console.log(res.status);
console.log(res.headers.get("content-type"));
const texto = await res.text();
const json = await res.json(); // se a resposta for JSON
```

O mesmo perfil usado nos comandos `get`/`post` e no servidor CDP é reutilizado pelo `fetch`, incluindo cookies de sessão e identidade fixa.

Compile ou use o binário Linux que já inclui a feature. No uso via CDP ou no contexto de página, o JavaScript enxerga e atualiza o mesmo armazenamento de cookies e web storage que os comandos `get`/`post` e o servidor CDP utilizam.

## Contribuições

O Vix é open source e está aberto a crescer em áreas que ainda não fazem parte do núcleo atual:

- Execução de scripts e DOM mínimo para páginas com JavaScript moderado
- Suporte a extração de texto de PDF (local ou remoto)
- Expansão do servidor MCP e do protocolo CDP

Issues e PRs são bem-vindos.
