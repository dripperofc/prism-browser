# Segurança — modelo e limites

## Princípios aplicados
- Conteúdo web é **não confiável**: nenhuma ponte expõe filesystem/processos/comandos.
- **IPC com allowlist**: só `nav:<url http(s)>` vindo de aba de início ainda não
  navegada, e `win:<url>` (window.open) validado; fila limitada; resto rejeitado com log.
- **Validação única de URLs**: `url::validate_navigation_url` é a porta de entrada de
  endereço digitado, recentes, favoritos e IPC (só http/https, host válido, sem controles).
- **Permissões negadas por padrão**; decisão persistida é por origem completa
  (esquema+host+porta). Privado: só memória da sessão.
- **Downloads**: nome derivado da URL com descarte de componentes de caminho
  (anti-traversal após percent-decoding), caminho único sem sobrescrever,
  aviso para extensões executáveis. Logs de download só com o nome do arquivo.
- **Privacidade por camada**: a `Store` recusa gravar/ler histórico e favoritos do
  perfil privado — a garantia não depende da UI acertar.
- **Logs**: URLs de aba privada são logadas só pelo host; nada de senhas/cookies
  (o log espelhado fica em `%APPDATA%\Prism Browser\prism.log`).
- **Listas de filtros são input não confiável**: teto de tamanho (20 MB), contagem
  mínima de regras, download atômico via arquivo temporário promovido só após validar.

## Limites honestos (WebView2)
- Não dá pra remover header `Cookie` de uma requisição — o bloqueio de cookies de
  terceiros **cancela** o subrecurso cross-site que traz o header.
- DNT não é injetável em subrecursos pelo host: sinal via header na navegação do
  documento + `navigator.doNotTrack` via init script.
- Chromium já particiona/bloqueia parte dos cookies cross-site por padrão; o efeito
  incremental do nosso bloqueio depende disso.
- Certificados: erros são tratados pelo motor (sem bypass nosso); não há override de UI.
- O isolamento privado é o do **ambiente incognito do WebView2** (provado p/
  localStorage e cookies; IndexedDB/cache seguem o mesmo mecanismo, sem teste dedicado).
- Extensões, cofre de senhas e sync **não** estão implementados — nada prometido.

## Superfícies revisadas nas auditorias
IPC, handlers de permissão/janela nova/download, parser de listas, import HTML de
favoritos, nomes de arquivo de download, logs, migração de banco (preserva dados).
