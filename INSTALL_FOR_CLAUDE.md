# Instrucoes de instalacao para o Claude

Escolha o fluxo conforme onde o usuario esta usando o Claude:

## 1. Claude Code (terminal com acesso a maquina)
1. No Windows (PowerShell, sem administrador), rode: powershell -ExecutionPolicy Bypass -File .\install.ps1
2. No Linux ou macOS, rode: bash ./install.sh
3. Os instaladores baixam o binario pronto da release v0.8.5 e, se o download falhar ou a plataforma nao tiver binario pronto (como macOS), compilam automaticamente com cargo build --release -p cli.
4. O servidor MCP vix fica registrado automaticamente no perfil de usuario.

## 2. Claude Desktop (app instalado)
1. Rode o mesmo instalador do passo acima (no Windows ele ja atualiza %APPDATA%\Claude\claude_desktop_config.json).
2. Peca ao usuario para reiniciar o Claude Desktop.

## 3. Claude online (claude.ai no navegador)
O navegador roda na nuvem e nao executa programas locais a partir de um ZIP. Ofereca as duas opcoes simples:
1. Uso rapido sem servidor: rodar vix --profile .\perfil text https://example.com --selector main --max-chars 4000 | clip e colar no chat.
2. Conector remoto MCP HTTP: definir VIX_MCP_TOKEN, subir vix --profile .\perfil mcp --http --port 8787 e expor http://127.0.0.1:8787/mcp via tunel HTTPS.

## Regra de economia de tokens
Prefira sempre vix_links antes de abrir paginas novas, depois vix_fetch_text com selector (ex.: main ou article) e max_chars enxuto, e vix_post para manter sessoes autenticadas.
