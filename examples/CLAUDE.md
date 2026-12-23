# Navegacao web economica com Vix

Ao consultar paginas web ou sistemas autenticados neste projeto, use sempre o servidor MCP do Vix:

1. Use vix_links (com selector e max_links) primeiro para listar os links sem carregar paginas inteiras.
2. Use vix_fetch_text passando selector (como main ou article) e max_chars entre 2000 e 6000.
3. Use vix_post para autenticacao; os cookies ficam salvos automaticamente no perfil persistente.
4. Evite carregar HTML bruto ou capturas de tela quando o texto extraido resolver a tarefa.
