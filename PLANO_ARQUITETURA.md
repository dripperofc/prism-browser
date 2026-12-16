# Plano de Arquitetura — Browser estilo Brave em Rust (Windows)

> **Status:** só plano/arquitetura (v2, revisado em 2026-12-16). Nenhum código de produto.
> **Fase 0 executada** (spike descartável): ver `spike-fase0/RESULTADO_FASE0.md` —
> gates estruturais aprovados (composição, abas, privada isolada, interceptação nativa,
> init script), com avisos de memória (~520 MB/3 abas) e latência de interceptação (43 ms, n=5).
> **MVP navegável criado** (`browser/`): carrega o Google (evidência em
> `browser/google-run.png` + `mvp-run.log`), com abas normal/privada, endereço, voltar/
> avançar/reload, histórico e favoritos em `browser-data.json`. Bloqueio real de listas
> continua sendo a Fase 2.
> **Codinome provisório:** `brave-like-rust` — **não** usar a marca "Brave" no produto final
> (risco de trademark). Nome definitivo é decisão em aberto.
> **Relação com o Brave:** nenhuma. Isto é um browser novo, inspirado no *conceito*
> (privacidade primeiro), usando o motor WebView2 da Microsoft via Rust.
>
> **v2 — o que mudou nesta revisão:** (1) descoberta crítica: o Wry **não expõe** callback
> público de interceptação de requisições — Shields ganha camada nativa própria (§2, §5.1);
> (2) WebViewManager com ciclo de vida de abas (§4); (3) layout egui×WebView2 como gate da
> Fase 0 (§3.1); (4) anti-fingerprint "padronizar primeiro, farbling estável depois" (§5.3);
> (5) VPN via **embeddable-dll-service** do WireGuard, não WireGuardNT direto (§6);
> (6) componentes que faltavam (§7) e roadmap reorganizado em Fases 0–7 (§8).

## 1. Objetivo e escopo decidido

| Decisão | Escolha |
|---|---|
| Plataforma (v1) | Windows desktop (10/11) |
| Linguagem da casca/UI/serviços | Rust |
| Motor web | **Wry + WebView2** (Chromium do sistema, via Microsoft Edge WebView2 Runtime) |
| Motor próprio (Servo/Chromium fork) | **Fora de escopo** — ver §10 |
| Recursos-alvo | Abas, histórico, favoritos, bloqueio de ads/trackers, modo privado, anti-fingerprint, VPN |

### Não-objetivos (v1)
- Não substituir o Chromium/WebView2: compatibilidade web vem do Edge/Chromium do sistema.
- Não montar rede própria de servidores VPN (infra de provedor é custo/operação contínua — §6).
- Não prometer o mesmo nível de anti-fingerprint do Brave (que patcheia o Chromium C++).
  Aqui o teto é imposto pelas APIs do WebView2 — ver §5.3.
- Sem carteira cripto, sem Leo/IA, sem sync em nuvem na v1.

## 2. Fatos verificados da plataforma (base do desenho, v2)

1. **Wry** (`tauri-apps/wry`, crate `wry`, doc verificada na 0.58.2) é a biblioteca Rust
   multiplataforma que usa WebView2 no Windows. Exige um event loop rodando e uma janela
   (`HasWindowHandle`). WebViews podem ser criadas como *child* da janela pai.
2. **Modo privado existe no Wry/Windows:** `WebViewBuilder::with_incognito(bool)`, que no
   WebView2 chama `SetIsInPrivateModeEnabled`. **Requer WebView2 Runtime >= 101.0.1210.39;
   em versões antigas a opção simplesmente não faz nada** (docs.rs). Nesse modo, o
   `WebContext` normal é ignorado — janela privada é um ambiente separado.
3. **⚠️ CORREÇÃO CRÍTICA — interceptação de requisições NÃO está no Wry.**
   O WebView2 nativo tem `AddWebResourceRequestedFilter` + evento `WebResourceRequested`
   (Microsoft Learn), **mas a lista pública de métodos do `WebViewBuilder` do Wry 0.58.2
   não inclui nenhum handler genérico de interceptação de requisições**.
   O que o Wry expõe é: `with_navigation_handler` (só navegação principal),
   `with_custom_protocol` (só esquemas customizados, não http/https),
   `with_permission_handler`, `with_download_*_handler`, `with_ipc_handler`.
   O Tauri tem `on_web_resource_request`, mas isso é API do Tauri, não do Wry —
   e há discussão aberta no repo do Wry (issue #1087) sobre essa lacuna.
   **Conclusão de arquitetura: o Shields não pode depender de uma API que o Wry não expõe.
   É preciso camada nativa WebView2 própria (§3, §5.1) — e prová-la na Fase 0.**
4. **Scripts de inicialização:** Wry permite injetar JS que roda antes dos scripts da página
   (`with_initialization_script`; no Windows, sempre também em subframes) — base do
   anti-fingerprint (§5.3). Workers/service workers **não** são cobertos por esse script.
5. **Permissões e downloads têm handler no Wry/Windows:** `with_permission_handler`
   (doc: "Fully supported via WebView2's PermissionRequested event") e
   `with_download_started/completed_handler` — viabilizam `permissions-manager` e
   `download-manager` (§7) sem COM cru.
6. **Proxy por WebView existe no Wry:** `with_proxy_config` (HTTP CONNECT e SOCKSv5) —
   plataforma Windows a confirmar na Fase 0; é a primitiva da VPN Fase A (§6).
7. **Custo da interceptação:** a Microsoft documenta custo de desempenho no
   `WebResourceRequested` pela comunicação entre processos (host × processo do browser).
   O matcher precisa ser rápido e chamado só quando necessário (§5.1).
8. **Perfis/contextos:** WebView2 suporta múltiplos perfis por ambiente; Wry expõe
   `WebContext`/perfil — base para separar perfil normal × privado.

Fontes: docs.rs `wry` 0.58.2 (WebViewBuilder), github `tauri-apps/wry` issue #1087,
Microsoft Learn (ICoreWebView2 / AddWebResourceRequestedFilter / WebResourceRequested),
wireguard.com/embedding.

## 3. Arquitetura proposta

```
┌─────────────────────────────────────────────────────────────────┐
│ Janela principal (tao, thread principal / COM STA)              │
│ ┌─────────────────────────────────────────────────────────────┐ │
│ │ Barra de abas (egui)                                        │ │
│ ├─────────────────────────────────────────────────────────────┤ │
│ │ Toolbar: [◀ ▶ ⟳] [endereço] [🛡] [🔒 VPN] [☰]   (egui)        │ │
│ ├──────────┬──────────────────────────────────────┬───────────┤ │
│ │ Painel   │  WebView2 da aba ativa               │ Barras de │ │
│ │ lateral  │  (child HWND gerenciado pelo         │ rolagem/  │ │
│ │ (egui,   │   WebViewManager, §4)                │ status    │ │
│ │ reserva  │                                      │ (egui)    │ │
│ │ espaço)  │                                      │           │ │
│ ├──────────┴──────────────────────────────────────┴───────────┤ │
│ │ Barra inferior: segurança / carregamento / VPN (egui)       │ │
│ └─────────────────────────────────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────────┘
      │ WebResourceRequested          │ init scripts
┌─────▼──────────────┐   ┌────────────▼─────────┐   ┌────────────┐
│ webview2-native    │   │ fingerprint-guard    │   │ storage    │
│ adapter COM (§5.1) │   │ (padronizar+farbling │   │ (SQLite)   │
└─────────┬──────────┘   │  estável, §5.3)      │   │ histórico  │
          │ veredito     └──────────────────────┘   │ favoritos  │
┌─────────▼──────────┐                              └────────────┘
│ shields-engine     │  lógica pura: listas, matcher,
│ (sem COM, testável)│  exceções por site, stats
└────────────────────┘
┌─────────────────────────────────────────────────────────────────┐
│ vpn-*: provider / config / service / status (§6) · rede (§7)    │
└─────────────────────────────────────────────────────────────────┘
```

### 3.1 Layout egui × WebView2 — gate da Fase 0, não detalhe
Uma WebView2 *child window* é um HWND nativo por cima do conteúdo desenhado pelo pai
(egui renderiza na janela principal). Consequência prática: **painéis egui não podem
sobrepor a área da WebView** — eles precisam *reservar* espaço no layout. Daí o desenho:

- **LayoutManager** (nosso componente): calcula os retângulos de cada região
  (abas, toolbar, webview, painel lateral, status) em *device pixels* e aplica:
  `WebView::set_bounds`/resize na webview, e prepara o `egui` só para as outras regiões.
- Casos obrigatórios de teste da Fase 0: **resize, maximizar/restaurar, múltiplos
  monitores com DPI diferentes, escalonamento 125%/150%**, troca rápida de aba.
  Se egui+child-WebView2 não compuser de forma estável, a Fase 0 **para aqui** e a
  alternativa (Slint, ou janelas separadas por região) é avaliada antes de qualquer feature.

### Workspace Rust proposto (v2)

```
brave-like-rust/
├─ Cargo.toml
├─ apps/desktop/                  # binário: tao+wry, layout, abas
├─ crates/
│  ├─ browser-core/               # tipos: TabId, ProfileId, navegação, eventos
│  ├─ webview-manager/            # ciclo de vida das abas (§4)
│  ├─ webview2-native/            # adapter COM do Windows (§5.1) — ÚNICO crate com COM cru
│  ├─ shields-engine/             # parse EasyList/uBO subset + matcher + stats (puro)
│  ├─ fingerprint-guard/          # init scripts padronizados (§5.3)
│  ├─ storage/                    # rusqlite: histórico, favoritos, settings, stats
│  ├─ session-manager/            # sessões/cookies por perfil (§7)
│  ├─ download-manager/           # downloads via handlers do Wry (§7)
│  ├─ permissions-manager/        # câmera/mic/localização/notificação (§7)
│  ├─ settings-manager/           # preferências tipadas (§7)
│  ├─ vpn-provider/               # provedores/contas (§6)
│  ├─ vpn-config/                 # importação/validação de config (§6)
│  ├─ vpn-service/                # embeddable-dll-service (§6)
│  ├─ vpn-status/                 # estado/link monitor (§6)
│  └─ network-monitor/            # vazamento DNS/WebRTC, kill-switch (§6/§7)
└─ assets/filterlists/            # listas empacotadas (offline) com hash
```

> Gestão de escopo: nem todo item precisa nascer como crate separado no dia 1 —
> `session/download/permissions/settings-manager` podem começar como módulos de
> `browser-core`/`storage` e virar crates quando crescerem. O que é crate desde o
> início, por fronteira dura: **`webview2-native`** (COM cru isolado) e
> **`shields-engine`** (lógica pura, zero COM, testável sem Windows).

### Decisões de tecnologia
- **Janela/UI:** `tao` + `wry`, casca em **egui** — aprovado *condicionado* aos testes
  de composição do §3.1 na Fase 0. Alternativa reservada: Slint.
- **Não usar Tauri como framework:** Tauri é para apps web; aqui o web é o *conteúdo*.
  (A API `on_web_resource_request` do Tauri entra só como **fallback avaliado na Fase 0**
  se a camada COM própria falhar — ver §5.1.)
- **Storage:** `rusqlite` (SQLite) em `%APPDATA%\<app>\`, WAL, um DB por perfil.
  Segredos via Windows Credential Manager/DPAPI — nunca em texto puro.
- **Threading:** WebViews/COM só na thread principal (STA). Matcher de filtros e DB
  fora do caminho quente; workers com canais `mpsc` de volta à UI.

## 4. WebViewManager — ciclo de vida das abas (novo na v2)

Uma WebView2 por aba funciona, mas cada controller carrega processos do Edge —
memória cresce rápido. Componente dedicado, dono de:

- **Criar/destruir** abas (controller, profile, bounds, handlers);
- **Suspender** abas inativas quando possível (descartar controller preservando estado
  mínimo: URL, título, posição de rolagem) e **restaurar** ao reativar;
- **Sessões separadas:** normais e privadas nunca compartilham manager nem storage;
- **Orçamento de memória:** limite de abas vivas (ex.: LRU), medido na Fase 0
  (critério de saída inclui consumo com N abas);
- Fechamento ordenado: fechar janela privada ⇒ destruir seus controllers (encerra a sessão).

Estado por aba (sem reter a WebView inteira): `url, title, histórico de navegação da aba,
perfil, contadores do Shields, favicon`. A política exata de suspensão é decisão da Fase 0/1,
mas a **fronteira** (manager como único dono dos controllers) é estrutural desde já.

## 5. Recursos de privacidade

### 5.1 Shields — bloqueio de ads/trackers (reescrito na v2)

**O problema (verificado, §2.3):** o Wry não expõe interceptação genérica de requisições.
Assumir `WebViewBuilder::...interceptar_tudo` não funciona.

**Desenho em duas camadas:**

1. **`shields-engine` (puro, sem COM):** parse de listas (EasyList/EasyPrivacy, subset
   documentado da sintaxe), índices em memória otimizados para consulta rápida
   (domínio → regras; caminho rápido por hash de host antes de regex), exceções por site,
   tipos de recurso (script/imagem/font/mídia/xhr/...), estatísticas por aba/sessão.
   Testável em CI sem abrir janela nenhuma.
2. **`webview2-native` (COM cru, isolado):** único crate que conhece a API COM do WebView2.
   Registra `AddWebResourceRequestedFilter` + handler `WebResourceRequested`, traduz
   cada requisição (URL, tipo, origem) para o `shields-engine` e aplica o veredito
   (cancelar ou deixar passar). Também trata **redirecionamentos** e recursos de terceiros.

**Como obter o `ICoreWebView2` para o adapter** — decisão da Fase 0, três candidatos
a prototipar nessa ordem:
 (a) a versão fixada do Wry expõe acesso ao controller/perfil no Windows? (não assumido);
 (b) `webview2-com` direto, substituindo o Wry **só no Windows** atrás de uma trait
     `WebViewHost` nossa (portabilidade preservada na abstração, COM no resto);
 (c) fallback: avaliar Tauri `on_web_resource_request` (verificar cobertura real:
     subrecursos, cancelamento e custo — questão aberta no Wry #1087).
**Gate:** a Fase 2 (Shields completo) só começa com **um** caminho provado na Fase 0.

**Desempenho:** a Microsoft documenta latência de IPC nesse evento. Mitigações no desenho:
filtro WebView2 já estreito (só contextos/tipos que importam), cache de vereditos por URL,
matcher com caminho rápido sem regex/binário, e **medição** na Fase 0 (tempo por requisição
e impacto em página pesada). Se custar caro, o matcher roda em thread separada com o evento
em modo deferral — nunca bloquear o processo do browser esperando disco/rede.

**Cosmetic filtering** (CSS por domínio via init script): fase posterior; é a parte mais
frágil do subset EasyList. **Limites honestos:** syntax uBO completa fora de alcance;
service workers podem escapar de parte da interceptação.

### 5.2 Modo privado (+ checklist de testes da revisão)

Primitiva: `with_incognito(true)` (§2.2). Testes obrigatórios (critério de saída da Fase 3):
- cookies da sessão privada **não** aparecem na normal (e vice-versa);
- histórico/favoritos/stats privados **nunca** escritos no DB normal;
- cache e storage (localStorage/IndexedDB) isolados por ambiente;
- fechar a última janela privada encerra a sessão (controllers destruídos);
- downloads da privada não entram no histórico normal (só aviso + arquivo salvo);
- Runtime < 101.0.1210.39 ⇒ recurso desabilitado **com aviso**, nunca fingindo funcionar.

### 5.3 Anti-fingerprint — "padronizar primeiro" (reescrito na v2)

Alterar valores aleatoriamente **aumenta** a identificabilidade (valores inconsistentes
entre si são um sinal forte). Estratégia invertida em relação à v1:

1. **Reduzir exposição** do que dá: minimizar APIs sensíveis quando o WebView2 permite.
2. **Padronizar entre usuários:** mesmos valores de UA/plataforma/languages para todos —
   a "multidão" é a proteção. Valores devem contar a **mesma história**
   (UA × plataforma × GPU × fontes coerentes).
3. **Sem aleatoriedade por carregamento.** Onde ruído é necessário (canvas/áudio),
   farbling **estável por sessão e por origem** (mesma origem, mesma sessão ⇒ mesmo valor;
   nunca muda no meio da navegação, nunca varia a cada load).
4. **Níveis configuráveis** (ex.: Padrão/Máximo) com default de compatibilidade alta —
   proteção nunca quebra login/captcha por padrão sem o usuário escolher.
5. **Testar quebra**: suítes públicas (Cover Your Tracks etc.) + lista de sites que
   quebram, como critério de saída. Meta realista e documentada — **não** "equivalente ao Brave".

Limite duro: páginas ainda enxergam sinais reais do Edge/Chromium (APIs novas, workers).
Isso reduz fingerprint; não elimina.

## 6. VPN — separada em 4 componentes, integração corrigida (v2)

A VPN do Brave é **serviço pago com rede de servidores**. Um clone não tem isso de graça;
e a integração técnica também mudou com a revisão:

| Componente | Responsabilidade |
|---|---|
| `vpn-provider` | provedores/conta/tipo de conexão (proxy × WireGuard) |
| `vpn-config` | importar e **validar** configurações (.conf/proxy) antes de aplicar |
| `vpn-service` | ligar/desligar de fato no Windows (ver abaixo) |
| `vpn-status` | estado, IP resultante, reconexão, monitoramento |

- **Fase A — proxy só do browser:** `with_proxy_config` do Wry (HTTP CONNECT/SOCKS5,
  §2.6 — confirmar no Windows na Fase 0). Sem driver, sem admin; escopo = só este browser,
  rotulado honestamente na UI ("VPN do navegador", não "do sistema").
- **Fase B — WireGuard do sistema, via `embeddable-dll-service`:**
  a página oficial do WireGuard recomenda esse caminho para embutir em apps Windows —
  *"It is highly recommended to use the embeddable-dll-service rather than WireGuardNT
  directly, as the former utilizes the latter inside."* Ou seja: **não** falar com o
  WireGuardNT/`wireguard.dll` de baixo nível direto; usar o serviço DLL embutível.
  Exige elevação (UAC), afeta o sistema inteiro. Chaves fora do DB em texto puro (DPAPI).
- **Proteção contra vazamento (qualquer fase que toque o sistema):** se o túnel cair,
  **kill-switch** — bloquear tráfego (regra de firewall do serviço) em vez de vazar em claro;
  `network-monitor` (§7) observa DNS/WebRTC vazando pra fora do túnel.
- **Fora de escopo:** operar servidores, assinatura própria, protocolo próprio.

## 7. Componentes que faltavam (adicionados na v2)

| Componente | Responsabilidade | Fase |
|---|---|---|
| `download-manager` | downloads, progresso, histórico (handlers do Wry, §2.5) | 1 |
| `permissions-manager` | câmera/mic/localização/notificação por site (handler do Wry, §2.5) | 1 (prompt), 3 (política fina) |
| `session-manager` | sessões, cookies por perfil, isolamento | 1 |
| `settings-manager` | preferências tipadas, sincronizadas com storage | 1 |
| `network-monitor` | estado de conexão, vazamento DNS/WebRTC, kill-switch | 5 |
| `update-manager` | update automático do app (assinado) | 6/7 |
| `crash-reporter` | registro local de falhas/crash dumps (opt-in p/ envio) | 6 |
| `password-manager` | credenciais em cofre (Credential Manager/DPAPI) — **fase própria, nunca SQLite puro** | 6 |
| `extension-manager` | avaliar WebExtensions no WebView2 (suporte/limites a verificar) | 6 (avaliação) |

**Testes automatizados** transversais desde a Fase 0: navegação, storage, isolamento de
perfil, e casos de bloqueio do Shields (fixtures de listas reais). Nada de feature de
privacidade sem teste correspondente.

## 8. Roadmap revisado — Fases 0–7 (gates, não calendário)

| Fase | Entrega | Critério de saída (gate) |
|---|---|---|
| **0. Prova arquitetural** | tao+wry+egui compondo (§3.1); 2 abas via WebViewManager; privada isolada de verdade; **interceptação nativa provada (§5.1, um dos 3 caminhos)** bloqueando 1 domínio; init script pré-página; medição de memória/CPU da interceptação | Os 4 comportamentos rodando no Windows **e** tabela escrita do que o WebView2 bloqueou. Sem isso, não avança |
| **1. Navegador funcional** | Abas completas, endereço, voltar/avançar/recarregar; histórico/favoritos; downloads; sessões; interface completa | Uso diário por uma semana sem crash; dados sobrevivem a restart |
| **2. Brave Shields** | EasyList/EasyPrivacy (subset), bloqueio + exceções por domínio + stats; terceiros e redirects | Fixtures de listas reais passando; impacto de latência medido e aceitável |
| **3. Privacidade** | Modo privado completo; isolamento de storage; limpeza automática; anti-vazamento básico | Checklist §5.2 inteiro verde |
| **4. Anti-fingerprint** | Padronização §5.3 + farbling estável onde preciso; níveis por site; testes de compatibilidade | Cover Your Tracks melhora **documentada**; zero quebra nos sites-teste do default |
| **5. VPN** | Fase A (proxy) → Fase B (embeddable-dll-service); kill-switch; network-monitor | IP externo = IP do túnel (teste independente); sem vazamento DNS/WebRTC |
| **6. Recursos avançados** | Extensões (se viável), password-manager, update automático, crash-reporter/diagnóstico | Cada recurso só entra com seu próprio teste de segurança |
| **7. Distribuição** | Installer MSI/NSIS, assinatura de código, updater, testes de segurança, build de produção | SmartScreen sem bloqueio indevido; update íntegro e assinado |

Ordem de valor: 0 → 1 → 2 → 3 → 4 → 5A → 6 → 7 → 5B.

## 9. Segurança do próprio app

- Conteúdo web é **não-confiável**: nenhuma ponte JS→Rust expõe filesystem/processos;
  IPC com allowlist e validação de tipos.
- Casca em egui (sem HTML próprio) elimina a classe inteira de XSS na UI do browser.
  (Cuidado: `webview2-native` é código `unsafe`/COM — isolado num crate só, revisado à parte.)
- Parser de filter lists com limites (tamanho, nº de regras) — listas são input externo.
- WebView2 Runtime: depender do runtime do sistema (atualizado pelo Windows Update);
  detectar versão mínima por recurso (incognito §2.2, UA §docs) e degradar com aviso.
- Zero telemetria por padrão; crash-report só com opt-in.

## 10. Alternativas descartadas (e por quê)

- **Converter o brave-core pra Rust:** inviável (Chromium C++ subjacente).
- **Fork do Chromium:** voltaria pra C++, build de dias — foge do objetivo Rust.
- **Servo como motor:** Rust puro é atraente, mas hoje incompatível/incompleto pra web geral; reavaliar no futuro.
- **Tauri como framework principal:** desenhado pra app-web, adiciona camada JS entre casca e
  conteúdo não-confiável. (O `on_web_resource_request` dele fica como fallback da Fase 0, §5.1.)
- **WireGuardNT direto:** a própria WireGuard recomenda o embeddable-dll-service (§6).

## 11. Decisões em aberto (antes/depois da Fase 0)

1. Caminho de interceptação (§5.1 a/b/c) — **decisão sai da Fase 0, não deste papel.**
2. egui vs. Slint para a casca — sai dos testes de composição (§3.1).
3. Nome definitivo do produto (evitar "Brave" — trademark).
4. Fontes/licenças das filter lists e periodicidade de update.
5. Modelo de VPN Fase A: só "traga seu proxy/config" ou provedor parceiro?
6. Code signing (certificado EV/OV tem custo anual) — Fase 7.

---
*Próximo passo (só com autorização): executar a Fase 0 — spike descartável provando
composição egui×WebView2, 2 abas, privada isolada e interceptação bloqueando 1 domínio,
com medições. O resultado (inclusive o que falhar) volta para este documento como v3.*

## 12. Estado real pós-consolidação (2026-12-16) — o que o código faz hoje

Esta seção manda no plano quando houver divergência: reflete o código auditado,
não intenções. (Commit `2044872` e seguintes.)

### Módulos (`browser/src/`)
| Módulo | Responsabilidade real |
|---|---|
| `main.rs` | casca eframe/egui (chrome, painéis, status), atalhos globais, autotests |
| `webview_manager.rs` | ciclo de vida das abas (criar/ativar/**suspender LRU, máx. 6 vivas**/restaurar/fechar), layout físico, fila IPC validada, empurrar dados da home |
| `platform.rs` | **única** camada COM do WebView2 (interceptação + timing) |
| `shields.rs` | trait `RequestFilter` + `TestDomainFilter` (só domínios de teste) + `InterceptStats` **por perfil** |
| `storage.rs` | SQLite em `%APPDATA%\Prism Browser\prism.db`; migra `browser-data.json` legado uma vez (renomeia p/ `.migrated`); guardas de perfil na camada de dados |
| `url.rs` | normalização + validação (só http/https) + regras da ponte IPC (`nav:`/`win:`) |
| `home.rs` | página inicial + builder de dados (privado recebe recentes=[] **na construção**) |
| `metrics.rs` | working set + CPU do próprio processo (status bar) |
| `profile.rs` / `zoom.rs` | perfil Normal×Private; escada de zoom |

### Correções de auditoria já aplicadas
- Favoritar em aba privada: botão desabilitado na UI **e** `Store` recusa gravar (teste).
- Home privada não recebe recentes nem stats do perfil normal (teste).
- Histórico privado nunca gravado/lido — garantia na `Store`, não só na UI (testes).
- IPC: `nav:` só da home (aba de início ainda não navegada) e só http(s); `win:` (window.open) só http(s); fila limitada a 64; resto rejeitado com log.
- Permissões de sites negadas por padrão (`PermissionResponse::Deny`); `window.open` negado como janela nova e roteado para a aba atual.
- Telemetria de interceptação: contagem e µs/requisição **da decisão** por perfil
  (medição feita antes de criar a resposta dummy — custo total do handler é maior).

### Evidências (o que foi realmente executado)
- `cargo test`: **16/16** (urls/IPC, zoom, stats por perfil, isolamento SQLite, migração, bounds DPI, memória).
- Regressão Google: carrega (título `Google`), stats normais 43 vistos; migração importou o legado e o DB foi conferido fora do app (python/sqlite3).
- Isolamento: `BROWSER_AUTOTEST_ISOLATION=1` → marcador plantado no normal, privada lê `null` → `PASS=true`; DB sem registros privados.
- Suspensão: `BROWSER_AUTOTEST_TABS=8` → 8 abas, 6 vivas, 2 suspensas; ativar suspensa → restaurada com zoom preservado, limite mantido.
- Maximizar/restaurar (`BROWSER_AUTOTEST_MAXIMIZE=1`): comandos executados sem crash; **sem prova visual** de DPI/multi-monitor.

### Ainda NÃO provado / pendências honestas
- DPI 125%/150%/200% e múltiplos monitores em hardware real (só matemática de bounds testada).
- eframe/winit em vez de tao+egui cru (desvio registrado na Fase 0; troca fica para decisão futura).
- Cookies/cache além de localStorage: isolamento é do ambiente incognito do WebView2 (testado localStorage; cookies/cache seguem o mesmo mecanismo, sem teste dedicado ainda).
- Suspensão perde estado de página não-URL (scroll/formulários) — restauração volta pela URL.
- Shields real (Fase 2), anti-fingerprint (Fase 4) e VPN (Fase 5): **não implementados** nesta etapa, por regra do escopo.

### Decisões fechadas por esta consolidação
1. Interceptação: caminho (a) da Fase 0 (`WebViewExtWindows`) — sem Tauri, sem `webview2-com` standalone.
2. Nome do produto/repo: **Prism Browser** (`dripperofc/prism-browser`).
3. Persistência: SQLite desde já; JSON só como legado migrado.
4. Permissões: negar por padrão até existir UI de permissões (Fase 3).
5. Limite de abas vivas: 6 (LRU) — revisável com medição de memória da árvore inteira.

## 13. Fase A implementada (2026-12-16) — fundação de navegador completo

Ordem de implementação do roadmap completo (§23 do documento-mestre do usuário):
Fase A (fundação) → B (Shields) → C (experiência) → D (privacidade/segurança) →
E (extensões) → F (recursos) → G (serviços/sync) → H (produção).
Cada fase só avança com `cargo fmt/check/test` verdes + execução no Windows + commit.

### Entregue na Fase A (com evidência)
- **Downloads**: handlers reais do Wry (início/conclusão), pasta configurável ou
  `%USERPROFILE%\Downloads`, caminho único sem sobrescrever, aviso por extensão
  perigosa, lista (abrir pasta/copiar endereço/remover), persistência no SQLite;
  privado só em memória. Provado: arquivo local via servidor com
  `Content-Disposition` → iniciado/concluído, linha `completed` no DB, arquivo no disco.
  Limite honesto: sem progresso/pausa (API do Wry não expõe).
- **Permissões**: persistidas por (perfil, host, tipo); sem decisão → nega e enfileira
  no painel (o handler síncrono não permite prompt modal sem travar a pump — decisão
  vale do próximo pedido do site). Privado: memória da sessão apenas.
- **Configurações**: mecanismo de busca, página inicial, pasta de downloads,
  máx. de abas vivas, restaurar sessão — persistidas e aplicadas (janela ⚙).
- **Sessão**: abas normais salvas (throttle 2s, sem sobrescrever com snapshot vazio
  durante carregamento — bug achado e corrigido com teste de execução) e restauradas
  na abertura (máx. 10). Privadas nunca entram.
- **Histórico completo**: busca no painel, apagar entrada individual, limpar tudo.
- **Favoritos completos**: pastas (criar/selecionar/agrupar), exportar/importar HTML
  (formato Netscape, com diálogo do sistema).
- **Suspensão/restauração**: LRU máx. configurável (2–20, padrão 6); restaura URL+zoom;
  **não** preserva scroll/formulários (limite documentado).
- **Banco versionado**: `user_version` 1→2 (settings/permissions/downloads/sessions +
  `bookmarks.folder`), preservando dados v1 (teste).
- **Testes de isolamento estendidos**: além de localStorage, cookie plantado no normal
  **não** aparece na privada (`document.cookie` vazio + `cookies_for_url` = 0) —
  `BROWSER_AUTOTEST_ISOLATION=1` → `PASS=true`. IndexedDB/cache: **não testados** ainda.
- **Logs**: espelho em `%APPDATA%\Prism Browser\prism.log`; URLs de aba privada
  são logadas só pelo host.

### Testes desta fase
`cargo fmt` limpo · `cargo test` **28/28** · build limpo ·
execuções: Google (regressão), restauração de sessão (2 aberturas encadeadas),
isolamento com cookie, download real (servidor local). DPI/multi-monitor visual: pendente.

### Ajuste posterior (mesmo dia)
- **Abertura padrão = Home interna**: `restore_session` desligado por padrão (opt-in nas Configurações).
  Motivo: abrir direto no site anterior (ex.: Google) era o comportamento indesejado na execução normal.
  Evidência: execução limpa sem autotests abre `Nova aba`/`about:blank` mesmo com sessão salva no DB.
- **Mecanismo de busca personalizado**: opção `custom` com template `{query}` (barra de endereço e Home),
  ao lado de Google/DuckDuckGo/Bing. Não é um índice de busca próprio — é a URL escolhida pelo usuário.

### Próxima fase
**Fase B — Prism Shields**: parser EasyList/EasyPrivacy (subset documentado),
motor no `shields.rs`/`platform.rs` existentes, cache/índices, exceções por site,
painel com contadores reais e atualização de listas em background.
