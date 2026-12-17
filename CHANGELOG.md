# Changelog

Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/1.0.0/).
Datas são de 2026-12-16 (todas as entregas iniciais no mesmo dia).

## [Não lançado] — evolução completa por fases

### Fase 0–1 (fundação e estabilidade)
- Megafundação: módulos separados, WebViewManager com suspensão LRU, SQLite versionado,
  correções de privacidade (favorito/home/stats privados), IPC validado, permissões negadas por padrão.
- Downloads com sanitização anti-traversal; permissões por origem completa;
  sessões sem sobrescrita vazia durante carregamento; autotests extraídos do `main.rs`.

### Fase 6 (núcleo) — Prism Shields
- Motor EasyList/EasyPrivacy (subset), painel Shields com stats reais, exceções por site,
  download de listas em background com validação, storage v3.
- DNT ligado (header na navegação + `navigator.doNotTrack`) e bloqueio de cookies de
  terceiros por cancelamento de subrecursos cross-site com Cookie.

### Interface e navegação
- Temas Escuro/Claro/Grafite; abas fixadas; menu de contexto de aba
  (fixar/duplicar/fechar outras/à direita); Gerenciador de tarefas;
  localizar na página (Ctrl+F); toggles de relógio/recentes da Home.
- Abertura padrão na Home (restaurar sessão vira opt-in); Brave Search como padrão.

### Corrigido
- Foco da barra de endereço contra roubo de foco da WebView filha.
- Travamento de navegação local com `GetHeader+free` dentro do callback (trocado por `Contains`).
- `cargo fmt` limpo; warnings de `close_menu`/`clone` em `Copy` corrigidos.

## [0.1.0] — MVP inicial
- Abas, endereço, histórico/favoritos em JSON, zoom, interceptação COM provada na Fase 0.
