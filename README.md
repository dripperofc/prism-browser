# Prism Browser

> Navegador desktop para Windows feito em **Rust**, com foco em privacidade.
> Inspirado no conceito do Brave, mas **sem nenhuma afiliação** com a Brave Software.

![Home do Prism Browser](browser/home-nova.png)

![Google carregado no Prism Browser](browser/google-run.png)

---

# Português (Brasil)

## O que é

O Prism Browser é um navegador em desenvolvimento ativo. A casca, a interface e os
serviços são escritos em Rust; o motor web é o **WebView2** (Chromium do sistema,
via Microsoft Edge WebView2 Runtime) acessado pela biblioteca `wry`, com uma camada
nativa COM própria para interceptar requisições — porque o Wry, sozinho, não expõe
essa interceptação (ver [`PLANO_ARQUITETURA.md`](PLANO_ARQUITETURA.md)).

## Status atual: MVP navegável (Fase 1 inicial)

Já funciona:

- Abas com título da página: abrir, fechar, trocar — incluindo abas **privadas** (incognito real do WebView2)
- Barra de endereço: endereço digitado ou busca (**Brave Search** padrão, Google, DuckDuckGo, Bing ou personalizada)
- Voltar, avançar e recarregar
- **Zoom por aba**: − / % / +, `Ctrl+−`, `Ctrl++` e `Ctrl+0` para redefinir, em níveis padrão de navegador
- **Suspensão de abas**: no máximo 6 WebViews vivas; as inativas são suspensas (LRU) e restauradas ao reativar, preservando URL e zoom
- Atalhos: `Ctrl+T` nova aba, `Ctrl+W` fechar, `Ctrl+Tab` alternar, `Ctrl+L` focar o endereço
- **Downloads**: salvar em pasta configurável (sem sobrescrever), aviso para arquivos perigosos, lista com abrir pasta/copiar endereço/remover; downloads privados ficam só na sessão
- **Permissões por site**: pedidos sem decisão são negados e aparecem no painel Permissões (permitir/bloquear por site; privado só vale na sessão)
- **Configurações persistidas** (mecanismo de busca — incluindo **personalizado** com `{query}` —, página inicial, pasta de downloads, máx. de abas vivas)
- **Abertura sempre na Home** por padrão; restaurar a sessão anterior é opt-in desligado nas Configurações
- Histórico e favoritos em **SQLite** (`%APPDATA%\Prism Browser\prism.db`), com migração automática do antigo `browser-data.json`; aba privada nunca grava nem lê esses dados
- Página inicial própria: busca, atalhos, visitados recentemente e estatísticas da sessão
- **Prism Shields**: motor de filtros EasyList/EasyPrivacy (parser com subset documentado em `shields.rs`),
  listas baixáveis em background com validação, exceções por site, painel com estatísticas reais da sessão
- **Temas** Escuro/Claro/Grafite, **abas fixadas** (menu de contexto: fixar/duplicar/fechar outras/à direita),
  **localizar na página** (`Ctrl+F`, via `window.find`) e **Gerenciador de tarefas** (estado das abas + suspender/reativar)
- Isolamento entre perfil normal e privado **provado em teste** (Fase 0 e autoteste `BROWSER_AUTOTEST_ISOLATION=1`)
- Segurança da ponte JS→Rust: IPC aceita só `nav:<url http(s)>` vindo da home, permissões de sites (câmera/mic/localização) negadas por padrão e `window.open` roteado para a aba atual após validação

## Branches

Cada branch tem uma responsabilidade. A única publicada inicialmente é a `main`.

| Branch | Descrição | Estado |
|---|---|---|
| `main` | Branch principal e publicada. Contém o MVP navegável, o plano de arquitetura, o spike da Fase 0 e a documentação. Código novo entra por aqui após teste básico. | ✅ Ativa |
| `fase-0-spike` | Snapshot isolado da prova arquitetural da Fase 0 (composição egui × WebView2, interceptação nativa, aba privada e init scripts), sem o produto. Hoje esse código está preservado em `spike-fase0/`; esta branch existe para congelar esse momento histórico. | 🗓️ Planejada |
| `fase-2-shields` | Implementação do bloqueio de anúncios e rastreadores (EasyList/EasyPrivacy), exceções por site e painel estilo Shields. | 🗓️ Planejada |
| `fase-4-fingerprint` | Anti-fingerprint: padronização da superfície exposta + ruído estável por sessão/origem, com níveis configuráveis. | 🗓️ Planejada |
| `fase-5-vpn` | VPN: proxy só do navegador (Fase A) e integração WireGuard via embeddable-dll-service com kill-switch (Fase B). | 🗓️ Planejada |

## Estrutura do repositório

```
.
├─ README.md                  # este arquivo (português primeiro, inglês depois)
├─ LICENSE                    # licença MIT
├─ PLANO_ARQUITETURA.md       # arquitetura, decisões técnicas e roadmap Fases 0–7
├─ browser/                   # o navegador (MVP navegável)
│  ├─ src/main.rs             # casca eframe/egui (chrome, painéis, status, autotests)
│  ├─ src/webview_manager.rs  # ciclo de vida das abas: criar/ativar/suspender/restaurar, layout, IPC validado
│  ├─ src/platform.rs         # ÚNICA camada COM do WebView2 (interceptação de requisições)
│  ├─ src/shields.rs          # decisão de bloqueio (trait) + estatísticas por perfil
│  ├─ src/storage.rs          # SQLite em %APPDATA% com guardas de privacidade por perfil
│  ├─ src/url.rs              # normalização/validação de URLs e da ponte IPC
│  ├─ src/home.rs             # página inicial e dados injetados (privado sem recentes)
│  ├─ src/metrics.rs          # memória/CPU do próprio processo
│  ├─ src/profile.rs          # perfil Normal × Private (chave de toda decisão de privacidade)
│  ├─ src/zoom.rs             # escada de níveis de zoom
│  ├─ src/settings.rs         # configurações persistidas (SQLite)
│  ├─ src/downloads.rs        # nome/caminho único/risco de downloads
│  └─ src/permissions.rs      # decisões de permissão por site + fila pendente
│  ├─ Cargo.toml              # dependências Rust do navegador
│  ├─ home-nova.png           # screenshot da página inicial
│  ├─ google-run.png          # screenshot com o Google carregado
│  └─ zoom-run.png            # screenshot do zoom a 175%
└─ spike-fase0/               # prova de arquitetura descartável da Fase 0
   ├─ RESULTADO_FASE0.md      # evidências, medições e veredito da Fase 0
   └─ src/main.rs             # spike: egui×WebView2, abas, privada, interceptação, init script
```

## Como rodar

Pré-requisitos:

- **Rust** (`rustc`/`cargo`) instalado;
- **WebView2 Runtime** — já vem com o Windows 10/11 atualizado
  (o modo privado exige Runtime ≥ 101.0.1210.39).

```powershell
cd browser
$env:CARGO_TARGET_DIR="$PWD\target"   # opcional: não herdar o target de outro projeto
cargo run
```

Ou compile e execute o binário:

```powershell
cd browser
cargo build
.\target\debug\browser.exe
```

Para testes automatizados, o navegador aceita variáveis de ambiente:
`BROWSER_AUTOTEST_URL` (abre direto num endereço), `BROWSER_AUTOTEST_ZOOM`
(percentual de zoom inicial, ex.: `175`), `BROWSER_AUTOTEST_ISOLATION=1`
(prova de isolamento normal × privado, com veredito no log),
`BROWSER_AUTOTEST_TABS=N` (cria N abas e exercita suspensão/restauração),
`BROWSER_AUTOTEST_MAXIMIZE=1` (maximiza e restaura a janela),
`BROWSER_AUTOTEST_DOWNLOAD=1` (+ `BROWSER_AUTOTEST_DOWNLOAD_URL`) dispara um
download real de teste e `BROWSER_QUIT_SECONDS` (encerra sozinho após N segundos).

Testes unitários: `cargo test` em `browser/` (16 testes — URLs/IPC, zoom,
estatísticas por perfil, isolamento no SQLite, migração legada, bounds de DPI).

## Roadmap

| Fase | Conteúdo | Estado |
|---|---|---|
| 0 | Prova arquitetural: composição egui × WebView2, interceptação nativa, privada isolada, init scripts | ✅ Concluída |
| 1 | MVP navegável + consolidação da fundação (módulos, SQLite, suspensão de abas) | 🟡 Em andamento |
| 2 | Shields: EasyList/EasyPrivacy, exceções por site, estatísticas de bloqueio | ⬜ Planejada |
| 3 | Privacidade: modo privado completo, isolamento de armazenamento, limpeza automática | ⬜ Planejada |
| 4 | Anti-fingerprint: padronização + farbling estável por sessão | ⬜ Planejada |
| 5 | VPN: proxy do navegador → WireGuard (embeddable-dll-service) com kill-switch | ⬜ Planejada |
| 6 | Recursos avançados: extensões (avaliação), cofre de senhas, atualização automática, crash-report | ⬜ Planejada |
| 7 | Distribuição: instalador, assinatura de código e updater | ⬜ Planejada |

## Limitações conhecidas (honestas)

- O motor é o WebView2 do sistema — não é um fork do Chromium nem o Servo.
  A compatibilidade com sites é a do Edge/Chromium instalado.
- Memória: cada aba roda em processos WebView2 separados. Medimos ~480 MB de
  working set somado com 1 aba (Google) e ~520 MB com 3 abas na Fase 0.
  A suspensão de abas (WebViewManager) está no plano por causa disso.
- O bloqueio de anúncios/rastreadores com listas reais ainda não está ligado:
  a interceptação existe, mas a lista atual só contém domínios de teste.
- Anti-fingerprint sobre WebView2 tem teto: reduz a exposição, não promete
  ficar invisível (detalhes no plano, §5.3).
- DPI 125%/150%/200% e múltiplos monitores **ainda não foram testados** em
  hardware real (o cálculo de bounds é coberto por teste unitário; falta a
  prova visual nesses fatores/monitores).
- Downloads via handlers do WebView2 não expõem progresso/pausa pela API do
  Wry: a lista mostra estado (iniciando/concluído/falhou), sem barra de progresso.
- O prompt de permissão é assíncrono por limitação da API síncrona do Wry:
  o pedido é negado, aparece no painel, e vale a partir do próximo pedido do site.
- DNT: o WebView2 não injeta header em subrecursos — o sinal vai como header
  `DNT: 1` na navegação do documento e via `navigator.doNotTrack` nas páginas.
  Bloqueio de cookies de terceiros cancela subrecursos cross-site que **trazem**
  o header `Cookie` (o host não consegue remover o header — cancela a requisição).

## Licença

MIT — veja [`LICENSE`](LICENSE).

---

# English

## What it is

**Prism Browser** is a desktop browser for Windows, written in **Rust**, focused on
privacy. It is inspired by the concept of Brave, but has **no affiliation** with
Brave Software.

The shell, UI and services are Rust; the web engine is the system **WebView2**
(Chromium, via the Microsoft Edge WebView2 Runtime) accessed through the `wry`
crate, plus a small native COM layer for request interception — because `wry`
alone does not expose generic request interception (see
[`PLANO_ARQUITETURA.md`](PLANO_ARQUITETURA.md), currently available in Portuguese).

![Google loaded in Prism Browser](browser/google-run.png)

## Current status: navigable MVP (initial Phase 1)

Already working:

- Tabs with page titles: open/close/switch — including **private** (incognito) tabs
- Address bar: typed addresses or search (**Brave Search** by default, Google, DuckDuckGo, Bing or custom)
- Back / forward / reload
- **Per-tab zoom**: − / % / +, `Ctrl+−`, `Ctrl++`, `Ctrl+0` to reset, standard browser levels
- History/bookmarks in **SQLite** (`%APPDATA%\Prism Browser\prism.db`, auto-migrated from the legacy JSON); private tabs never read or write them
- Custom home page: search, shortcuts, recently visited and session statistics
- **Prism Shields**: EasyList/EasyPrivacy filter engine (documented parser subset in `shields.rs`),
  background list downloads with validation, per-site exceptions, panel with real session statistics
- **Themes** Dark/Light/Graphite, **pinned tabs** (context menu: pin/duplicate/close others/right),
  **find in page** (`Ctrl+F`, via `window.find`) and a **Task Manager** (tab states + suspend/reactivate)
- Normal/private profile isolation proven by automated test runs (Phase 0 + `BROWSER_AUTOTEST_ISOLATION=1`)
- Tab suspension: at most 6 live WebViews (configurable); inactive tabs are suspended (LRU) and restored on activation
- Downloads: configurable folder, no overwriting, dangerous-file warning, open-folder/copy-link/remove; private downloads are session-only
- Per-site permissions panel (requests without a saved decision are denied and queued for your decision; private decisions are session-only)
- Persisted settings (search engine — **Brave Search** by default, including a **custom** `{query}` template — home page, download folder, live-tab limit)
- **Starts on the Home page by default**; restoring the previous session is an opt-in setting (off by default)
- JS→Rust bridge hardening: IPC accepts only `nav:<http(s) url>` from the home page, site permissions denied by default, `window.open` routed into the current tab after validation

## Branches

Each branch has a single responsibility. Initially, only `main` is published.

| Branch | Description | Status |
|---|---|---|
| `main` | Default, published branch. Contains the navigable MVP, architecture plan, Phase 0 spike and docs. New work lands here after a basic build test. | ✅ Active |
| `fase-0-spike` | Isolated snapshot of the Phase 0 architectural spike (egui × WebView2 composition, native interception, private tab, init scripts), without the product. Today that code lives in `spike-fase0/`; this branch is meant to freeze that historical moment. | 🗓️ Planned |
| `fase-2-shields` | Ad/tracker blocking (EasyList/EasyPrivacy), per-site exceptions and a Shields-style panel. | 🗓️ Planned |
| `fase-4-fingerprint` | Anti-fingerprinting: standardize the exposed surface + session/origin-stable farbling, with configurable levels. | 🗓️ Planned |
| `fase-5-vpn` | VPN: browser-only proxy (Phase A) and WireGuard via embeddable-dll-service with kill-switch (Phase B). | 🗓️ Planned |

## Repository layout

```
.
├─ README.md                  # this file (Portuguese first, English second)
├─ LICENSE                    # MIT license
├─ PLANO_ARQUITETURA.md       # architecture, technical decisions and Phases 0–7 roadmap (PT)
├─ browser/                   # the browser (navigable MVP)
│  ├─ src/main.rs             # eframe/egui shell (chrome, panels, status, autotests)
│  ├─ src/webview_manager.rs  # tab lifecycle: create/activate/suspend/restore, layout, validated IPC
│  ├─ src/platform.rs         # the ONLY WebView2 COM layer (request interception)
│  ├─ src/shields.rs          # block decision (trait) + per-profile statistics
│  ├─ src/storage.rs          # SQLite in %APPDATA% with per-profile privacy guards
│  ├─ src/url.rs              # URL normalization/validation and IPC bridge rules
│  ├─ src/home.rs             # home page and injected data (private gets no recents)
│  ├─ src/metrics.rs          # own-process memory/CPU
│  ├─ src/profile.rs          # Normal × Private profile (key of every privacy decision)
│  ├─ src/zoom.rs             # zoom level ladder
│  ├─ src/settings.rs         # persisted settings (SQLite)
│  ├─ src/downloads.rs        # download naming/unique path/risk classification
│  └─ src/permissions.rs      # per-site permission decisions + pending queue

│  ├─ Cargo.toml              # browser Rust dependencies
│  ├─ home-nova.png           # home page screenshot
│  ├─ google-run.png          # screenshot with Google loaded
│  └─ zoom-run.png            # screenshot at 175% zoom
└─ spike-fase0/               # disposable Phase 0 architectural spike
   ├─ RESULTADO_FASE0.md      # Phase 0 evidence, measurements and verdict (PT)
   └─ src/main.rs             # spike: egui×WebView2, tabs, private mode, interception, init scripts
```

## Running it

Requirements: **Rust** and the **WebView2 Runtime** (ships with up-to-date
Windows 10/11; private mode needs Runtime ≥ 101.0.1210.39).

```powershell
cd browser
$env:CARGO_TARGET_DIR="$PWD\target"   # optional: don't inherit another project's target dir
cargo run
```

Automation hooks (used by our test runs): `BROWSER_AUTOTEST_URL` (open a URL
directly), `BROWSER_AUTOTEST_ZOOM` (initial zoom percent, e.g. `175`),
`BROWSER_AUTOTEST_ISOLATION=1` (normal×private isolation proof, verdict in log),
`BROWSER_AUTOTEST_TABS=N` (creates N tabs; exercises suspension/restore),
`BROWSER_AUTOTEST_MAXIMIZE=1` (maximizes/restores the window),
`BROWSER_AUTOTEST_DOWNLOAD=1` (+ `BROWSER_AUTOTEST_DOWNLOAD_URL`) triggers a real
test download, and `BROWSER_QUIT_SECONDS` (auto-exit after N seconds).

Unit tests: `cargo test` in `browser/` (16 tests — URLs/IPC, zoom, per-profile
stats, SQLite isolation, legacy migration, DPI bounds).

## Roadmap

| Phase | Content | Status |
|---|---|---|
| 0 | Architectural proof: egui × WebView2 composition, native interception, isolated private mode, init scripts | ✅ Done |
| 1 | Navigable MVP: tabs, address bar, back/forward, history, bookmarks, zoom | 🟡 In progress |
| 2 | Shields: EasyList/EasyPrivacy, per-site exceptions, blocking stats | ⬜ Planned |
| 3 | Privacy: full private mode, storage isolation, automatic data cleanup | ⬜ Planned |
| 4 | Anti-fingerprinting: standardization + session-stable farbling | ⬜ Planned |
| 5 | VPN: browser proxy → WireGuard (embeddable-dll-service) with kill-switch | ⬜ Planned |
| 6 | Advanced: extensions (evaluation), password vault, auto-update, crash reports | ⬜ Planned |
| 7 | Distribution: installer, code signing and updater | ⬜ Planned |

## Known limitations (honest ones)

- The engine is the system WebView2 — not a Chromium fork and not Servo.
  Web compatibility is whatever the installed Edge/Chromium provides.
- Memory: each tab runs in separate WebView2 processes. We measured ~480 MB of
  summed working set with 1 tab (Google) and ~520 MB with 3 tabs in Phase 0.
  Tab suspension (WebViewManager) is in the plan for this reason.
- Real ad/tracker blocking lists are not enabled yet: interception exists, but
  the current list only contains test domains.
- Anti-fingerprinting on WebView2 has a ceiling: it reduces exposure; it does
  not promise invisibility (details in the plan, §5.3).
- DPI 125%/150%/200% and multi-monitor setups are **not yet tested on real
  hardware** (bounds math is unit-tested; visual proof on those factors/monitors is pending).
- Wry's download handlers expose no progress/pause: the list shows state only.
- Permission prompts are asynchronous by necessity (the Wry handler is synchronous):
  requests are denied, queued in the panel, and apply from the site's next request.
- DNT: WebView2 cannot inject headers into subresource requests — the signal goes
  as a `DNT: 1` header on document navigation plus `navigator.doNotTrack` in pages.
  Third-party cookie blocking cancels cross-site subresource requests that **carry**
  a `Cookie` header (the host cannot strip headers — it cancels the request).

## License

MIT — see [`LICENSE`](LICENSE).
