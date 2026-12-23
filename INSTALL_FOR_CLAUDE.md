# Instrucoes de instalacao para o Claude

Se o usuario baixou e descompactou este repositorio e pediu para voce instalar o Vix:

1. Identifique o sistema operacional da maquina.
2. No Windows (PowerShell, sem administrador), execute: powershell -ExecutionPolicy Bypass -File .\install.ps1
3. No Linux ou macOS, execute: bash ./install.sh
4. Os instaladores tentam baixar o binario pronto da release v0.6.0 e, se o download falhar ou a arquitetura nao tiver binario pronto (como macOS), compilam automaticamente com cargo build --release -p cli.
5. Se voce nao tiver acesso a terminal nesta conversa, entregue ao usuario o comando exato do passo 2 ou 3 para ele colar no terminal.
6. Depois da instalacao, valide o servidor MCP enviando uma linha initialize via stdin para o binario instalado com --profile <pasta-perfil> mcp.
7. A partir dai, prefira sempre vix_links antes de abrir paginas novas, vix_fetch_text com selector (ex.: main ou article) e max_chars enxuto, e vix_post para manter sessoes autenticadas.
