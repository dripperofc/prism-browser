# Desempenho — medições reais

Números abaixo são de execuções reais nesta máquina (Windows, build debug),
registrados nos logs (`FINAL stats ... media_us=`, `mem_mb=`, `pior_frame_ms=`).
Build release deve ser igual ou melhor; trate os valores como ordem de magnitude.

## Interceptação (Shields)
- Custo médio **da decisão** (parse da URI + filtro, sem disco/rede no caminho):
  ~25–190 µs/requisição dependendo da página (Google: ~88–228 µs nas medições;
  decisão inclui leitura do header Cookie quando o bloqueio está ligado).
- O caminho crítico **não** faz I/O: regras em memória, exceções em HashSet,
  contadores atômicos por perfil.
- Downloads de listas rodam em thread separada (curl) — nunca na thread da UI.

## Memória
- Processo principal (casca Rust): ~90–115 MB de working set.
- Árvore completa com WebView2: ~480 MB (1 aba Google, 8 processos) a ~520 MB
  (3 abas, 10 processos) de working set **somado** (páginas compartilhadas contam
  em cada processo — o valor é teto, não RSS único).
- Mitigação: suspensão LRU (padrão 6 WebViews vivas, configurável 2–20),
  abas fixadas/ativa nunca suspensas.

## Responsividade da interface
- `FRAME_LENTO` é logado quando um frame passa de 300 ms; o pior frame da sessão
  vai no log de encerramento (`pior_frame_ms`).
- Otimizações aplicadas após relato de travamento ao arrastar a janela:
  caches de 2 s para favoritos/histórico (sem SQL por frame), snapshot único do
  `nav` por frame (um lock), `set_visuals` só quando o tema muda, checagem de
  sessão throttled a 500 ms.
- O move programático (autoteste) não reproduziu travamento além do 1º frame
  (~1,0–1,5 s de criação da primeira WebView2). O arraste manual com o mouse
  tem log dedicado (`diag-manual.log`) para comparação.

## Limites conhecidos
- Memória/CPU **por aba** não são expostos pelo WebView2 — o Task Manager mostra
  só o processo e o estado real das abas (sem estimativas inventadas).
- Suspensão restaura por URL (scroll/formulários se perdem) — rebuild da WebView.
