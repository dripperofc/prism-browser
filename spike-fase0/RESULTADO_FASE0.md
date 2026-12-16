# Resultado da Fase 0 — Prova arquitetural (brave-like-rust)

> Executado em 2026-12-16, Windows, rustc/cargo 1.99.0, WebView2 Runtime **159.0.4402.55**.
> Spike descartável em `spike-fase0/` (código `src/main.rs`, logs `fase0-run.log`/`fase0-run2.log`).
> **Não é código de produto** — é evidência para decidir a Fase 1.

## Veredito: gates estruturais PASSARAM, com 2 avisos quantitativos

| Critério da Fase 0 (plano §8) | Resultado | Evidência |
|---|---|---|
| tao+wry+egui compondo (layout §3.1) | ✅ (via eframe/winit, ver Desvios) | egui reservou toolbar/status; WebView2 ocupou o centro (`layout: x=0 y=22 w=1100 h=708`). Troca de abas clicada pelo usuário na execução reaplicou o layout sem quebrar |
| Duas abas independentes | ✅ | aba1 (example.com) e aba2 (página local de bloqueio) com IDs/handlers próprios |
| Modo privado realmente isolado | ✅ na 2ª execução* | Sequência deliberada: aba1 carregou → plantou `localStorage.marcador='normal-plantado'` (confirmado via IPC) → **só então** a privada foi criada e leu `marcador=null` |
| Interceptação nativa de requisições | ✅ caminho (a) funcionou | `WebViewExtWindows::webview()`/`environment()` do wry 0.58.2 expõem o `ICoreWebView2`; handler + filtro `*` registrados nas 3 webviews (tokens 20/21/22) |
| Bloqueio de 1 domínio de teste | ✅ 3/3 | `blocked.invalid`: `tracker.js`, `pixel.gif` e `api.json` (fetch) cancelados via resposta dummy; título da página virou `bloqueio-fetch-falhou` |
| Scripts antes dos scripts da página | ✅ | Init script trocou o título das 3 abas para `FASE0-INIT-OK::<aba>` (DOMContentLoaded) e inseriu banner visível |
| Consumo de memória | ⚠️ alto | Árvore completa: **10 processos, 519,6 MB de working set somado** (processo principal: 110,4 MB) com 3 webviews em 2 ambientes (normal+privado). WS somado superestima (páginas compartilhadas contam em cada processo), mas a ordem de grandeza é: WebView2 é pesado e o WebViewManager (§4) precisará de orçamento/suspensão de abas |
| Latência da interceptação | ⚠️ alta (amostra pequena) | Tempo médio no handler: **43,1 ms/requisição (n=5)**. Inclui criação da resposta dummy por requisição e aquecimento de COM; precisa profiling na Fase 2 (cache de respostas, caminho rápido) antes de qualquer promessa de desempenho |
| Resize / maximizar / DPI / multi-monitor | ◐ parcial | Resize comum ocorreu (h 706→708) sem quebra. **DPI≠100% e multi-monitor NÃO testados** (ambiente sf=1, 1 monitor) — ficam como dívida explícita da Fase 1 |

\* A 1ª execução (`fase0-run.log`) teve um defeito de ordenação: a privada leu o marcador
*antes* de a aba normal plantá-lo — resultado `null` não provava nada. Corrigido na 2ª
execução com máquina de estados (plantar → criar privada → ler); é a 2ª que vale.

## Desvios em relação ao plano (registrados, não escondidos)

1. **eframe/winit em vez de tao+egui-winit+glow direto.** O `egui-winit` integra com o
   winit; o eframe já embrulha winit+egui+glow. O tao é um fork do winit — a mecânica
   provada (janela pai desenhando egui nas bordas + child HWND do WebView2 no centro)
   é a mesma. A integração tao+egui crua continua sendo trabalho da casca na Fase 1,
   com risco residual baixo. Nota: no eframe 0.33 o `Frame` não tem `window()`, mas
   implementa `HasWindowHandle` — foi assim que as webviews foram criadas (`build_as_child(&*frame)`).
2. **Caminho (a) de interceptação venceu** (plano §5.1): não foi preciso o caminho (b)
   `webview2-com` standalone nem o fallback Tauri. O adapter COM (`webview2-native`)
   continua necessário como crate isolado — o spike usou a API direto no `main.rs`.
3. **Artefato da 1ª build:** o ambiente tinha `CARGO_TARGET_DIR` apontando para
   `D:\RustTubeMusic-Android\target`, então a primeira compilação gerou o exe lá.
   Nenhum código daquele projeto foi lido/alterado. Builds seguintes usaram
   `target/` local do spike (`$env:CARGO_TARGET_DIR="$PWD\target"`).

## O que o WebView2/Wry bloqueou

Nada do que o spike precisou. Os limites já mapeados no plano seguem valendo:
sem interceptação pública no Wry (contornado via `WebViewExtWindows`),
incognito exige Runtime ≥101 (aqui: 159), init scripts não cobrem workers.

## Recomendação

**Autorizar a Fase 1** (navegador funcional), carregando dois orçamentos explícitos
vindos desta prova:
- **Memória:** WebViewManager com limite de abas vivas + suspensão (§4) deixa de ser
  "nice to have" — ~520 MB somados para 3 abas é o ponto de partida medido.
- **Latência de interceptação:** medir de novo com matcher real e respostas cacheadas
  antes de ligar o Shields por padrão em toda requisição.
E uma dívida de teste: DPI/multi-monitor na Fase 1, quando a casca definitiva (tao) entrar.

Logs brutos: `fase0-run.log` (1ª execução, teste de isolamento inválido por ordem),
`fase0-run2.log` (válida). Para reproduzir: `cargo run` com `FASE0_SECONDS=25` para
auto-encerrar; sem a variável, fica aberto para clique manual nas abas.
