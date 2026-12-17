# Funcionalidades — estado real

Legenda: ✅ funcionando e testado · [!] parcial/limitação · ⬜ pendente

## Navegação e abas
- ✅ Abas normal/privadas, fechar/duplicar/reabrir fechada (Ctrl+Shift+T), busca de abas (Ctrl+Shift+A)
- ✅ Abas fixadas (menu de contexto, protegidas da suspensão, persistem na sessão)
- ✅ Menu de contexto da aba: fixar, duplicar, fechar outras, fechar à direita
- ✅ Suspensão LRU configurável (padrão 6 vivas), restauração por URL+zoom
- ✅ Voltar/avançar/recarregar, parar via reload? (recarregar existe; botão parar usa o reload — sem stop dedicado)
- ✅ Zoom por aba (botões + Ctrl++/-/0, escada padrão de navegador)
- ✅ Localizar na página (Ctrl+F via `window.find` do Chromium)
- ✅ Leitor rudimentar (Ctrl+F9 injeta CSS no body — do Kilo Code)
- ⬜ Grupos de abas, abas verticais, arrastar e soltar, split view, workspaces
- [!] Omnibox sem dropdown de sugestões (navega/busca direto)

## Prism Shields
- ✅ Motor EasyList/EasyPrivacy (subset documentado), listas baixáveis/atualizáveis, exceções por site
- ✅ Painel Shields com contadores reais por perfil e µs médio de decisão
- [!] Sem filtragem cosmética e sem opções `domain=`/`third-party` (fora do subset)
- [!] DNT: header na navegação do documento + `navigator.doNotTrack`
- [!] Cookies de terceiros: cancela subrecursos cross-site **com** Cookie; ramo sem prova de runtime local

## Privacidade e segurança
- ✅ Modo privado isolado (localStorage/cookie provados; dados nunca persistem)
- ✅ Permissões por origem (esquema+host+porta), negadas por padrão, painel de decisão/revogação
- ✅ IPC com allowlist por origem e formato; `window.open` roteado e validado
- ✅ Downloads com sanitização anti-traversal e aviso de arquivo perigoso
- ⬜ Fingerprint Guard, limpeza automática configurável, containers por site

## Dados
- ✅ Histórico (busca, apagar entrada, limpar), favoritos com pastas + import/export HTML
- ✅ Downloads persistidos (privados só na sessão), configurações persistidas
- ✅ Sessão restaurável (opt-in; padrão abre a Home)
- ⬜ Pastas aninhadas de favoritos, importação de outros navegadores, backup criptografado

## Interface
- ✅ Temas Escuro/Claro/Grafite; sidebar de painéis (histórico/favoritos/downloads/permissões/tasks/find)
- ✅ Home minimalista Brave/Edge com toggles de relógio/recentes
- [!] Agrupar por data no histórico (simples); reordenar favoritos: pendente
- ⬜ Tema customizado, sidebar recolhível estilo Arc, animações de abertura de aba

## Extensões / sync / IA / VPN
- ⬜ Extensões WebView2 (a API do Wry suporta `with_browser_extensions_enabled`/`with_extensions_path` — não ligado)
- ⬜ Sync, IA, VPN/Tor (requerem infraestrutura/provedor — ver PLANO_ARQUITETURA §6/§13)
