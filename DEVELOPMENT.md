# Desenvolvimento

## Pré-requisitos
- Rust (rustc/cargo estáveis) e WebView2 Runtime ≥ 101.0.1210.39 (incognito);
  o padrão atual é bem superior. `curl` do Windows é usado só p/ baixar listas.
- Node 18+ apenas para as skills de design em `.agents/skills` (opcional p/ código).

## Rodar compilações e testes (a partir de `browser/`)
```powershell
$env:CARGO_TARGET_DIR="$PWD\target"   # importante se CARGO_TARGET_DIR global aponta pra outro projeto
cargo fmt
cargo check
cargo test
cargo clippy
cargo run
```

## Autotests por variáveis de ambiente
O binário aceita ganchos de teste (nenhum ativo por padrão):

| Variável | Efeito |
|---|---|
| `BROWSER_AUTOTEST_URL` | primeira aba abre direto na URL |
| `BROWSER_AUTOTEST_ZOOM` | aplica zoom inicial (%) na primeira aba |
| `BROWSER_AUTOTEST_ISOLATION=1` | prova normal×privado (localStorage+cookie) e fecha ao concluir |
| `BROWSER_AUTOTEST_DOWNLOAD=1` (+`_DOWNLOAD_URL`) | dispara clique de download real |
| `BROWSER_AUTOTEST_TABS=N` | cria N abas e exercita suspensão/restauração |
| `BROWSER_AUTOTEST_MAXIMIZE=1` | maximiza e restaura a janela |
| `BROWSER_AUTOTEST_MOVE=1` | move a janela programaticamente (diagnóstico de frame) |
| `BROWSER_QUIT_SECONDS=N` | encerra sozinho após N segundos (logs de `FINAL`) |

Logs da execução vão pra `prism.log` em `%APPDATA%\Prism Browser\`
(e stdout quando redirecionado). Frames >300 ms são logados como `FRAME_LENTO`.

## Banco de dados
- Arquivo: `%APPDATA%\Prism Browser\prism.db` (SQLite, `user_version` atual = 3).
- Migrações incrementais em `storage.rs::migrate` — nunca apagar dados do usuário.
- `browser-data.json` legado (cwd/exe) é importado uma vez e renomeado para `.migrated`.

## Convenções
- Uma responsabilidade por módulo; COM do WebView2 **só** em `platform.rs`.
- Nada de métrica/estatística inventada: contadores vêm de eventos reais.
- Funcionalidade nova = interface + backend + persistência (se aplicável) + teste + doc.
- Não declarar concluído sem evidência de execução (ver `PROGRESS.md`).
