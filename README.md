# Vix (v0.8.8)

Navegador headless leve em Rust para sessoes persistentes e extracao de texto limpo via MCP, reduzindo tokens em agentes como Claude Code e Claude Desktop.

## Instalacao em 1 comando

- Windows (PowerShell, sem administrador): `powershell -ExecutionPolicy Bypass -File .\install.ps1`
- Linux ou macOS: `bash ./install.sh`
- Guia direto para agentes: veja `INSTALL_FOR_CLAUDE.md` (e `examples/CLAUDE.md` para instrucoes de projeto).

## Uso no Claude

Peca normalmente para navegar: o servidor MCP prioriza `vix_links` para escolher URLs e `vix_fetch_text` com `selector` (tag, `#id`, `.classe`) e `max_chars`, com fallback automatico para `og:title`, `og:description` e JSON-LD.

## Opcoes avancadas

Subcomandos extras: `serve` (CDP na porta `9222`), `mcp --http --port 8787` (com `VIX_MCP_TOKEN`), `--proxy`, `--ca-cert`, `--import-state` / `--export-state` e feature opcional `js-v8`.
