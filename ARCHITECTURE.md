# Arquitetura — Prism Browser

Stack: **Rust + eframe/egui** (casca) + **Wry/WebView2** (motor Chromium do sistema)
+ **SQLite** (`rusqlite`, bundled) em `%APPDATA%\Prism Browser\prism.db`.
A integração COM crua do WebView2 vive em **um único módulo** (`platform.rs`).

## Módulos (`browser/src/`)

| Módulo | Responsabilidade |
|---|---|
| `main.rs` | Casca egui: chrome (abas/endereço/zoom), painéis/janelas (histórico, favoritos, downloads, permissões, Shields, tasks, find, settings), sessão/snapshot por frame, autotests via env |
| `autotests.rs` | Autotests dirigidos por env (isolamento, download, abas em massa, maximizar, mover) — `impl App` separado do `main.rs` |
| `webview_manager.rs` | Ciclo de vida das abas: criar/ativar/**suspender LRU**/restaurar/fechar, layout físico (bounds/DPI), fila IPC validada, empurrar dados da home, handlers (load/título/IPC/permissão/janela nova/downloads) |
| `platform.rs` | **Única** camada COM: `WebResourceRequested` → decisão do filtro (+ bloqueio de cookie de terceiros) → resposta dummy; leitura de headers/cookie via `Contains` |
| `shields.rs` | `RequestFilter` (trait), `FilterEngine` (parser EasyList subset), `ShieldsFilter` (engine + exceções por site), `InterceptStats` por perfil, `TestDomainFilter`, download de listas |
| `storage.rs` | SQLite versionado (v3): history, bookmarks(+pasta), settings, permissions, downloads, sessions, filter_lists, shields_exceptions. Guardas por perfil na camada de dados |
| `permissions.rs` | Origem completa (esquema+host+porta), decisão (salva → aplica; senão nega + enfileira) |
| `downloads.rs` | Nome seguro a partir da URL (anti-traversal), caminho único, classificação de risco |
| `settings.rs` | `Settings` tipado e persistido (busca, home, downloads, abas vivas, sessão, tema, toggles da Home, DNT/cookies) |
| `url.rs` | Normalização/validação (só http/https) e regras da ponte IPC |
| `home.rs` | Página inicial (HTML/CSS/JS) + builder de dados injetados (privado sem recentes) |
| `metrics.rs` | Memória/CPU do próprio processo (Win32) |
| `profile.rs` / `zoom.rs` | Perfil Normal×Private; escada de zoom |

## Fluxos principais

**Nova aba** → `WebViewManager::create` monta o builder (handlers + incognito se
privada + init script DNT se ligado) → `platform::register_interception` registra
o handler COM → `activate` garante WebView viva e aplica o limite LRU.

**Requisição web** → handler COM lê URI + tipo de recurso → `ShieldsFilter.decide_ctx`
(exceção do site da página → engine EasyList) → se liberada e bloqueio de cookies
ligado e for cross-site com header Cookie → resposta dummy cancela → stats por perfil.

**IPC (home → casca)**: a página posta `nav:<url>`; a casca só aceita de abas de
início ainda não navegadas, com URL http(s) válida. `window.open` entra como `win:`.

**Navegação**: endereço/search → `url::normalize_with_engine_custom` (Brave padrão)
→ `validate_navigation_url` → `load_url`. Histórico/favoritos só via `Store`
(o perfil privado é recusado na camada de dados).

## Banco (SQLite, `user_version`)
- v1: `history`, `bookmarks`
- v2: `settings`, `permissions`, `downloads`, `sessions`, `bookmarks.folder`
- v3: `filter_lists`, `shields_exceptions`

Migrações são incrementais e preservam dados; JSON legado (`browser-data.json`)
é importado uma vez e renomeado para `.migrated`.

## Decisões registradas
- Interceptação via `WebViewExtWindows` do Wry (caminho provado na Fase 0) — sem Tauri/standalone.
- eframe/winit em vez de tao cru (mesma mecânica, menos risco de integração).
- Sem dependência de rede nova: listas baixam via `curl` do sistema, em thread separada.
