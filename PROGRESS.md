# Prism Browser — Progresso (fases verificáveis)

Critério: `[x]` só com código + teste evidência · `[!]` parcial/limitação técnica · `[ ]` pendente.

## Fase 0 — Auditoria
- [x] Auditoria completa do repo (módulos, wiring Rust↔egui↔Wry↔WebView2, SQLite/migrações)
- [x] Baseline de testes executada (30 testes no início desta evolução)
- [x] Bugs mapeados: favorito/home privada vazando p/ normal, IPC sem validação, JSON não-atômico, downloads sem sanitização, origem só por host

## Fase 1 — Estabilidade
- [x] Downloads: sanitização anti-traversal (`%2e%2e%2f`), nome único, aviso de risco, persistência por perfil
- [!] Downloads: sem progresso/pausa (a API de handlers do Wry não expõe; WebView2 COM expõe a operação, mas o wry não a entrega)
- [x] Permissões por **origem completa** (esquema+host+porta)
- [x] Sessão: não sobrescreve com snapshot vazio durante carregamento (bug achado por teste de execução)
- [x] Logs sem caminho completo de download e sem URL de aba privada (só host)
- [x] `main.rs` reduzido: autotests extraídos p/ `autotests.rs`; settings/downloads/permissions em módulos próprios

## Fase 2 — Interface
- [x] Tema Escuro/Claro/**Grafite** (persistido)
- [!] Tema Custom (cor de destaque/fundo): pendente — hoje só 3 temas fixos
- [x] Barra superior reconstruída ao longo das entregas (endereço com foco corrigido, cadeado HTTPS, stats Shields clicáveis)
- [!] Animações: só microtransições CSS da Home; animações de abertura/fechamento de aba pendentes
- [ ] Arrastar para reordenar abas / entre janelas

## Fase 3 — Home
- [x] Home minimalista (Brave/Edge) com tokens, favicons reais nos atalhos, recentes compactos
- [x] Toggles persistidos: relógio e recentes ligáveis/desligáveis
- [!] Personalização além dos toggles (papel de parede, colunas, reordenar): pendente
- [x] Busca da Home com Brave (padrão)/Google/DDG/Bing/personalizada

## Fase 4 — Navegação
- [x] Abas fixadas (protegidas da suspensão, persistem na sessão), menu de contexto (fixar/duplicar/fechar outras/à direita)
- [x] Reabrir aba fechada (Ctrl+Shift+T, últimas 10), duplicar (Ctrl+Shift+D), busca de abas (Ctrl+Shift+A)
- [x] Localizar na página (Ctrl+F via `window.find`)
- [!] Grupos de abas / abas verticais / arrastar: pendentes
- [!] Omnibox com sugestões (histórico/favoritos/abas): pendente — endereço navega e busca, sem dropdown de sugestões

## Fase 5 — Gerenciadores
- [x] Downloads (lista, estado real, abrir pasta, copiar endereço, remover; privado só na sessão)
- [x] Permissões (painel de pendentes + decisões salvas, revogar; privado só na sessão)
- [x] Configurações persistidas (busca, home, downloads, abas vivas, sessão, tema, toggles da Home, DNT/cookies)
- [x] Favoritos com pastas + import/export HTML; Histórico com busca, apagar entrada, limpar
- [!] Limpeza de histórico por período: pendente (existe limpar tudo)

## Fase 6 — Privacidade / Prism Shields
- [x] Motor EasyList/EasyPrivacy (subset documentado em `shields.rs`): âncoras, prefixo, curingas, exceções `@@`, tipos de recurso
- [x] Painel Shields: contadores reais (vistos/bloqueados por perfil), exceção por site, regras carregadas
- [x] Listas: baixar (EasyList/EasyPrivacy/personalizada) em background com validação, ativar/desativar, apagar, upsert no DB
- [!] Filtragem cosmética e bloqueio por `domain=`/`third-party`: **não** suportados pelo subset (documentado no parser)
- [!] DNT: header só na navegação do documento + `navigator.doNotTrack` (WebView2 não injeta header em subrecursos)
- [!] Cookies de terceiros: cancela subrecursos cross-site **com** header Cookie (não remove o header — a API não permite); ramo não exercitado em runtime local (Chromium não enviou o cookie no setup)
- [ ] Fingerprint Guard (Fase D do roadmap-mestre §5.4/§D): pendente, limites do WebView2 se aplicam

## Fase 7 — Recursos exclusivos
- [x] Reader rudimentar (Ctrl+F9, CSS injetado no body — do Kilo Code)
- [ ] Sidebar configurável, Workspaces, Split View: pendentes
- [ ] Tradução, RSS/News, Playlist, IA: pendentes (não há infraestrutura declarada)

## Fase 8 — Desempenho
- [x] Suspensão LRU configurável (2–20 vivas) + fixadas protegidas
- [x] Task Manager: estado real das abas (viva/suspensa/privada), suspender/reativar/fechar, mem/CPU do processo
- [x] Métricas: µs/decisão do Shields por perfil, pior frame logado (`FRAME_LENTO >300ms`)
- [!] Memória/CPU **por aba**: WebView2 não expõe — o painel mostra só o processo (sem estimativas disfarçadas)
- [ ] DPI 125/150/200% e multi-monitor em hardware real (bounds têm teste unitário)

## Fase 9 — Finalização (parcial)
- [x] `cargo fmt`, `cargo test` (34), `cargo clippy` executados nesta evolução
- [x] Documentação: README, PLANO_ARQUITETURA (§12/§13), ARCHITECTURE, FEATURES, SECURITY, PERFORMANCE, DEVELOPMENT, CHANGELOG, este PROGRESS
- [ ] Instalador, assinatura, auto-update: pendentes (Fase H do roadmap-mestre)
- [ ] Testes de DPI/multi-monitor e sites com login/mídia pesados: pendentes
