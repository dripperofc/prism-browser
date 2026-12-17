#![windows_subsystem = "windows"]
//! Prism Browser — casca (eframe/egui).
//!
//! Organização (consolidação da fundação):
//! - `webview_manager`: ciclo de vida das abas/WebViews, layout, IPC validado;
//! - `platform`: única camada COM (WebView2);
//! - `shields`: decisão de bloqueio + estatísticas por perfil (filtro de teste por ora);
//! - `storage`: SQLite em %APPDATA%, com guardas de privacidade por perfil;
//! - `url`: normalização/validação de navegação e da ponte IPC;
//! - `home`: página inicial e dados injetados (privado nunca recebe recentes);
//! - `metrics`: memória/CPU do próprio processo;
//! - este arquivo: somente a casca gráfica e os ganchos de autoteste.

mod autotests;
mod downloads;
mod home;
mod metrics;
mod permissions;
mod platform;
mod profile;
mod settings;
mod shields;
mod storage;
mod url;
mod webview_manager;
mod zoom;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui;

use metrics::{working_set_mb, ProcessMetrics};
use profile::Profile;
use serde::{Deserialize, Serialize};
use shields::{load_engine_from_texts, FilterEngine, InterceptStats, ShieldsFilter};
use storage::Store;
use webview_manager::{Destino, SharedState, WebViewManager};

pub fn log(msg: &str) {
    println!("[browser] {msg}");
    let _ = std::io::stdout().flush();
    // Espelho em arquivo local (%APPDATA%\Prism Browser\prism.log), best-effort.
    use std::sync::OnceLock;
    static PATH: OnceLock<std::path::PathBuf> = OnceLock::new();
    let path = PATH.get_or_init(|| {
        let base = std::env::var("APPDATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::PathBuf::from("."));
        let dir = base.join("Prism Browser");
        let _ = std::fs::create_dir_all(&dir);
        dir.join("prism.log")
    });
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "[browser] {msg}");
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct SessionTab {
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    pinned: bool,
}

/// Monta o motor de filtros a partir das listas habilitadas no banco.
fn engine_from_store(store: &Store) -> FilterEngine {
    let textos: Vec<String> = store
        .list_filter_lists()
        .unwrap_or_default()
        .iter()
        .filter(|m| m.enabled)
        .filter_map(|m| match std::fs::read_to_string(&m.path) {
            Ok(t) => Some(t),
            Err(e) => {
                log(&format!("lista {} ilegível ({}): {e}", m.name, m.path));
                None
            }
        })
        .collect();
    load_engine_from_texts(&textos)
}

fn filters_dir() -> std::path::PathBuf {
    let base = std::env::var("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("."));
    base.join("Prism Browser").join("filters")
}

struct App {
    manager: WebViewManager,
    store: Arc<Store>,
    stats: Arc<InterceptStats>,
    shields_filter: Arc<ShieldsFilter>,
    addr: String,
    show_hist: bool,
    show_fav: bool,
    show_tabs_mgr: bool,
    tabs_mgr_query: String,
    reader_mode: bool,
    reader_tabs: std::collections::HashSet<usize>,
    criado_em: Option<Instant>,
    ultimo_rect: Option<(i32, i32, u32, u32)>,
    ultimo_push_home: Option<Instant>,
    autotest_zoom_done: bool,
    autotabs_done: bool,
    iso_stage: u8,
    iso_priv_id: Option<String>,
    iso_logged: bool,
    autodl_done: bool,
    maximize_stage: u8,
    metrics: ProcessMetrics,
    mem_mb: Option<f64>,
    cpu_pct: f64,
    ultima_medicao: Option<Instant>,
    focus_addr: bool,
    settings: settings::Settings,
    show_settings: bool,
    show_downloads: bool,
    show_perms: bool,
    show_shields: bool,
    shield_custom_url: String,
    show_tasks: bool,
    show_find: bool,
    find_query: String,
    find_focus_pending: bool,
    hist_query: String,
    fav_folder: String,
    fav_new_folder: String,
    extra_folders: Vec<String>,
    last_session_json: String,
    last_session_save: Option<Instant>,
    closed_tabs: Vec<(String, String, Profile)>,
    dnt: bool,
    block_third_party_cookies: bool,
    show_bookmarks_bar: bool,
    ultimo_frame: Option<Instant>,
    pior_frame_ms: f64,
    move_stage: u8,
    move_ultimo: Option<Instant>,
    addr_hold: bool,
    cache_favs: Vec<storage::Entry>,
    cache_favs_at: Option<Instant>,
    cache_hist: Vec<storage::Entry>,
    cache_hist_at: Option<Instant>,
    last_session_check: Option<Instant>,
    tema_aplicado: String,
}

impl App {
    fn new() -> Self {
        let store = match Store::open_default() {
            Ok(s) => {
                log("SQLite aberto");
                Arc::new(s)
            }
            Err(e) => {
                log(&format!(
                    "SQLite indisponível ({e}); usando banco em memória (sem persistência)"
                ));
                Arc::new(Store::open_in_memory())
            }
        };
        let settings = settings::Settings::load(&store);
        let sessao_inicial = store.load_session(Profile::Normal).unwrap_or_default();
        let shared = Arc::new(Mutex::new(SharedState::default()));
        let stats = Arc::new(InterceptStats::new());
        let shields_filter = Arc::new(ShieldsFilter::new(engine_from_store(&store)));
        shields_filter.set_exceptions(store.shields_exceptions().unwrap_or_default());
        let filtro: Arc<dyn shields::RequestFilter> = shields_filter.clone();
        let mut manager = WebViewManager::new(shared, store.clone(), filtro, stats.clone());
        manager.set_search_engine(settings.search_engine.clone());
        manager.set_search_custom(settings.search_custom_url.clone());
        manager.set_dnt(settings.dnt);
        manager.set_block_third_party_cookies(settings.block_third_party_cookies);
        manager.set_home_flags(settings.home_show_clock, settings.home_show_recents);
        manager.set_max_alive(settings.max_alive_tabs);
        manager.set_download_dir(settings.download_dir.clone());
        let dnt = settings.dnt;
        let block_third_party_cookies = settings.block_third_party_cookies;
        let show_bookmarks_bar = settings.show_bookmarks_bar;
        Self {
            manager,
            store,
            stats,
            shields_filter,
            addr: String::new(),
            show_hist: false,
            show_fav: false,
            show_tabs_mgr: false,
            tabs_mgr_query: String::new(),
            reader_mode: false,
            reader_tabs: std::collections::HashSet::new(),
            criado_em: None,
            ultimo_rect: None,
            ultimo_push_home: None,
            autotest_zoom_done: false,
            autotabs_done: false,
            iso_stage: 0,
            iso_priv_id: None,
            iso_logged: false,
            autodl_done: false,
            maximize_stage: 0,
            metrics: ProcessMetrics::new(),
            mem_mb: None,
            cpu_pct: 0.0,
            ultima_medicao: None,
            focus_addr: false,
            settings,
            show_settings: false,
            show_downloads: false,
            show_perms: false,
            show_shields: false,
            shield_custom_url: String::new(),
            show_tasks: false,
            show_find: false,
            find_query: String::new(),
            find_focus_pending: false,
            hist_query: String::new(),
            fav_folder: String::new(),
            fav_new_folder: String::new(),
            extra_folders: Vec::new(),
            last_session_json: sessao_inicial,
            last_session_save: None,
            closed_tabs: Vec::new(),
            dnt,
            block_third_party_cookies,
            show_bookmarks_bar,
            ultimo_frame: None,
            pior_frame_ms: 0.0,
            move_stage: 0,
            move_ultimo: None,
            addr_hold: false,
            cache_favs: Vec::new(),
            cache_favs_at: None,
            cache_hist: Vec::new(),
            cache_hist_at: None,
            last_session_check: None,
            tema_aplicado: String::new(),
        }
    }

    fn recarregar_shields(&self) {
        self.shields_filter.reload(engine_from_store(&self.store));
        self.shields_filter
            .set_exceptions(self.store.shields_exceptions().unwrap_or_default());
    }

    fn baixar_lista(&self, nome: &str, url: &str) {
        let slug: String = nome
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let slug = slug.trim_matches('-').to_string();
        let dest = filters_dir().join(format!(
            "{}.txt",
            if slug.is_empty() { "lista" } else { &slug }
        ));
        let store = self.store.clone();
        let filtro = self.shields_filter.clone();
        let nome = nome.to_string();
        let url = url.to_string();
        log(&format!("baixando lista {nome} em segundo plano…"));
        std::thread::spawn(move || match shields::download_filter_list(&url, &dest) {
            Ok(count) => {
                match store.upsert_filter_list(&nome, &url, &dest.to_string_lossy(), count) {
                    Ok(_) => {
                        let engine = engine_from_store(&store);
                        filtro.reload(engine);
                        log(&format!("lista {nome} atualizada: {count} regras"));
                    }
                    Err(e) => log(&format!("gravar lista {nome}: {e}")),
                }
            }
            Err(e) => log(&format!("download da lista {nome} falhou: {e}")),
        });
    }

    /// Favoritos do perfil normal com cache de 2s (evita SQL a cada frame,
    /// o que pesava durante repaint contínuo, ex.: arrastar a janela).
    fn favoritos_cache(&mut self) -> Vec<storage::Entry> {
        let fresco = self
            .cache_favs_at
            .map(|t| t.elapsed() < std::time::Duration::from_secs(2))
            .unwrap_or(false);
        if !fresco {
            self.cache_favs = self.store.bookmarks(Profile::Normal).unwrap_or_default();
            self.cache_favs_at = Some(Instant::now());
        }
        self.cache_favs.clone()
    }

    fn historico_cache(&mut self, profile: Profile) -> Vec<storage::Entry> {
        if profile.is_private() {
            return Vec::new();
        }
        let fresco = self
            .cache_hist_at
            .map(|t| t.elapsed() < std::time::Duration::from_secs(2))
            .unwrap_or(false);
        if !fresco {
            self.cache_hist = self.store.history(Profile::Normal, 500).unwrap_or_default();
            self.cache_hist_at = Some(Instant::now());
        }
        self.cache_hist.clone()
    }

    /// Salva a sessão normal (abas normais não-home) se mudou — no máx. a cada 2s.
    fn salvar_sessao_se_mudou(&mut self) {
        // Throttle da própria checagem (snapshot+serde a cada frame pesava no arraste).
        let deve_checar = self
            .last_session_check
            .map(|t| t.elapsed() >= std::time::Duration::from_millis(500))
            .unwrap_or(true);
        if !deve_checar {
            return;
        }
        self.last_session_check = Some(Instant::now());
        if !self.settings.restore_session {
            return;
        }
        let abertas: Vec<SessionTab> = (0..self.manager.len())
            .filter_map(|i| {
                let t = &self.manager.tabs()[i];
                if t.profile.is_private() || t.is_start {
                    return None;
                }
                let u = self.manager.url_de(i);
                if url::validate_navigation_url(&u) {
                    Some(SessionTab {
                        title: self.manager.titulo(i),
                        url: u,
                        pinned: t.pinned,
                    })
                } else {
                    None
                }
            })
            .collect();
        // Nunca escrever [] por engano enquanto uma aba normal ainda está
        // carregando a primeira URL (nav ainda vazio nesses frames).
        if abertas.is_empty() {
            let tem_pendente = self
                .manager
                .tabs()
                .iter()
                .any(|t| t.profile == Profile::Normal && !t.is_start);
            if tem_pendente {
                return;
            }
        }
        let json = serde_json::to_string(&abertas).unwrap_or_default();
        let janela_ok = self
            .last_session_save
            .map(|t| t.elapsed() >= std::time::Duration::from_secs(2))
            .unwrap_or(true);
        if json != self.last_session_json && janela_ok && !json.is_empty() {
            if let Err(e) = self.store.save_session(Profile::Normal, &json) {
                log(&format!("salvar sessão: {e}"));
            }
            self.last_session_json = json;
            self.last_session_save = Some(Instant::now());
        }
    }

    fn medir(&mut self) {
        let agora = Instant::now();
        let deve = self
            .ultima_medicao
            .map(|t| t.elapsed() >= std::time::Duration::from_secs(2))
            .unwrap_or(true);
        if deve {
            self.mem_mb = working_set_mb();
            self.cpu_pct = self.metrics.cpu_percent();
            self.ultima_medicao = Some(agora);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // Diagnóstico de travamento: registra frames muito lentos.
        {
            let agora = Instant::now();
            if let Some(prev) = self.ultimo_frame {
                let dt_ms = prev.elapsed().as_secs_f64() * 1000.0;
                if dt_ms > self.pior_frame_ms {
                    self.pior_frame_ms = dt_ms;
                }
                if dt_ms > 300.0 {
                    log(&format!("FRAME_LENTO dt={dt_ms:.0}ms"));
                }
            }
            self.ultimo_frame = Some(agora);
        }
        // Autoteste de movimento (BROWSER_AUTOTEST_MOVE=1): move a janela
        // programaticamente para reproduzir travamento ao arrastar.
        if std::env::var("BROWSER_AUTOTEST_MOVE").is_ok() && self.move_stage < 12 {
            let deve = self
                .move_ultimo
                .map(|t| t.elapsed() >= std::time::Duration::from_millis(700))
                .unwrap_or(true);
            if deve {
                let (x, y) = if self.move_stage % 2 == 0 {
                    (220.0, 160.0)
                } else {
                    (520.0, 320.0)
                };
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
                log(&format!(
                    "AUTOTEST_MOVE stage={} -> ({x},{y})",
                    self.move_stage
                ));
                self.move_stage += 1;
                self.move_ultimo = Some(Instant::now());
            }
        }
        if self.manager.is_empty() {
            self.criado_em = Some(Instant::now());
            let isolamento = std::env::var("BROWSER_AUTOTEST_ISOLATION").is_ok();
            let autotest_url = std::env::var("BROWSER_AUTOTEST_URL")
                .ok()
                .filter(|u| !u.trim().is_empty());
            let autotest_tabs = std::env::var("BROWSER_AUTOTEST_TABS").is_ok();
            let autodownload = std::env::var("BROWSER_AUTOTEST_DOWNLOAD").is_ok();

            // Restaura a última sessão (só sem autotests ativos).
            if self.settings.restore_session
                && !isolamento
                && !autodownload
                && autotest_url.is_none()
                && !autotest_tabs
            {
                if let Some(payload) = self.store.load_session(Profile::Normal) {
                    if let Ok(sessao) = serde_json::from_str::<Vec<SessionTab>>(&payload) {
                        let validas: Vec<&SessionTab> = sessao
                            .iter()
                            .filter(|t| url::validate_navigation_url(&t.url))
                            .take(10)
                            .collect();
                        if !validas.is_empty() {
                            log(&format!("restaurando sessão com {} aba(s)", validas.len()));
                            for t in &validas {
                                let idx = self.manager.create(
                                    frame,
                                    Profile::Normal,
                                    Destino::Url(t.url.clone()),
                                );
                                if t.pinned {
                                    self.manager.set_pinned(idx, true);
                                }
                            }
                            self.manager.activate(frame, 0);
                        }
                    }
                }
            }
            if self.manager.is_empty() {
                let destino = if isolamento || autodownload {
                    Destino::Url("https://example.com".into())
                } else if let Some(u) = autotest_url {
                    log(&format!("autoteste: primeira aba -> {u}"));
                    Destino::Url(u)
                } else if !self.settings.home_page.trim().is_empty()
                    && self.settings.home_page.trim() != "start"
                {
                    let u = url::normalize_with_engine_custom(
                        &self.settings.home_page,
                        &self.settings.search_engine,
                        &self.settings.search_custom_url,
                    );
                    if url::validate_navigation_url(&u) {
                        Destino::Url(u)
                    } else {
                        Destino::Start
                    }
                } else {
                    Destino::Start
                };
                let idx = self.manager.create(frame, Profile::Normal, destino);
                self.manager.activate(frame, idx);
            }
        }

        if !self.autotest_zoom_done {
            if let Ok(v) = std::env::var("BROWSER_AUTOTEST_ZOOM") {
                if let Ok(pct) = v.parse::<f64>() {
                    self.manager.aplicar_zoom(0, pct / 100.0);
                    self.autotest_zoom_done = true;
                }
            }
        }
        self.passo_autotabs(frame);
        self.passo_autodownload();
        self.passo_isolamento(ctx, frame);
        self.passo_maximizar(ctx);
        self.manager.processar_pendentes();
        self.salvar_sessao_se_mudou();

        let deve_push_home = self.manager.tabs().iter().any(|t| t.is_start && t.alive())
            && self
                .ultimo_push_home
                .map(|t| t.elapsed() >= std::time::Duration::from_millis(2500))
                .unwrap_or(true);
        if deve_push_home {
            self.manager.empurrar_home_data();
            self.ultimo_push_home = Some(Instant::now());
        }
        self.medir();

        // Aplica o tema visual só quando ele muda (set_visuals todo frame custava no repaint).
        if self.tema_aplicado != self.settings.theme {
            match self.settings.theme.as_str() {
                "light" => ctx.set_visuals(egui::Visuals::light()),
                "graphite" => {
                    let mut v = egui::Visuals::dark();
                    v.panel_fill = egui::Color32::from_rgb(24, 27, 34);
                    v.window_fill = egui::Color32::from_rgb(24, 27, 34);
                    ctx.set_visuals(v);
                }
                _ => ctx.set_visuals(egui::Visuals::dark()),
            }
            self.tema_aplicado = self.settings.theme.clone();
        }

        // Atalhos: zoom (imediato) + ações com frame (adiadas via flags).
        // Atalhos globais (captura eventos brutos para funcionar mesmo com foco
        // na barra de endereço ou em outros widgets).
        let teclas: Vec<(egui::Key, egui::Modifiers)> = {
            let mut v = Vec::new();
            for ev in &ctx.input(|i| i.events.clone()) {
                if let egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } = ev
                {
                    if *pressed {
                        v.push((*key, *modifiers));
                    }
                }
            }
            v
        };
        // Ctrl + rolagem do mouse para zoom.
        let scroll_delta: f32 = {
            let mut s = 0.0_f32;
            for ev in &ctx.input(|i| i.events.clone()) {
                if let egui::Event::MouseWheel {
                    delta, modifiers, ..
                } = ev
                {
                    if modifiers.ctrl {
                        s -= delta.y;
                    }
                }
            }
            s
        };
        let tecla_pressionada = |k: egui::Key, m: egui::Modifiers| {
            teclas.iter().any(|(key, mods)| *key == k && *mods == m)
        };
        let ctrl = teclas.iter().any(|(_, m)| m.ctrl);
        let shift = teclas.iter().any(|(_, m)| m.shift);
        let alt = teclas.iter().any(|(_, m)| m.alt);
        let mais = teclas
            .iter()
            .any(|(k, _)| *k == egui::Key::Equals || *k == egui::Key::Plus);
        let menos = teclas.iter().any(|(k, _)| *k == egui::Key::Minus);
        let zero = teclas.iter().any(|(k, _)| *k == egui::Key::Num0);
        let tecla_t = teclas.iter().any(|(k, _)| *k == egui::Key::T);
        let tecla_w = teclas.iter().any(|(k, _)| *k == egui::Key::W);
        let tecla_tab = teclas.iter().any(|(k, _)| *k == egui::Key::Tab);
        let tecla_l = teclas.iter().any(|(k, _)| *k == egui::Key::L);
        let tecla_shift_t = teclas
            .iter()
            .any(|(k, m)| *k == egui::Key::T && m.ctrl && m.shift);
        let tecla_shift_tab = teclas
            .iter()
            .any(|(k, m)| *k == egui::Key::Tab && m.ctrl && m.shift);
        let tecla_shift_d = teclas
            .iter()
            .any(|(k, m)| *k == egui::Key::D && m.ctrl && m.shift);
        let tecla_pageup = teclas.iter().any(|(k, _)| *k == egui::Key::PageUp);
        let tecla_pagedown = teclas.iter().any(|(k, _)| *k == egui::Key::PageDown);
        let tecla_d = teclas.iter().any(|(k, m)| *k == egui::Key::D && m.ctrl);
        let tecla_h = teclas.iter().any(|(k, m)| *k == egui::Key::H && m.ctrl);
        let tecla_j = teclas.iter().any(|(k, m)| *k == egui::Key::J && m.ctrl);
        let tecla_n = teclas
            .iter()
            .any(|(k, m)| *k == egui::Key::N && m.ctrl && m.shift);
        let tecla_alt_d = teclas.iter().any(|(k, m)| *k == egui::Key::D && m.alt);
        let tecla_f = teclas.iter().any(|(k, m)| *k == egui::Key::F && m.ctrl);
        let tecla_f11 = teclas.iter().any(|(k, _)| *k == egui::Key::F11);
        let tecla_devtools = teclas
            .iter()
            .any(|(k, m)| (*k == egui::Key::I && m.ctrl && m.shift) || *k == egui::Key::F12);
        let tecla_1 = teclas.iter().any(|(k, _)| *k == egui::Key::Num1);
        let tecla_2 = teclas.iter().any(|(k, _)| *k == egui::Key::Num2);
        let tecla_3 = teclas.iter().any(|(k, _)| *k == egui::Key::Num3);
        let tecla_4 = teclas.iter().any(|(k, _)| *k == egui::Key::Num4);
        let tecla_5 = teclas.iter().any(|(k, _)| *k == egui::Key::Num5);
        let tecla_6 = teclas.iter().any(|(k, _)| *k == egui::Key::Num6);
        let tecla_7 = teclas.iter().any(|(k, _)| *k == egui::Key::Num7);
        let tecla_8 = teclas.iter().any(|(k, _)| *k == egui::Key::Num8);
        let tecla_9 = teclas.iter().any(|(k, _)| *k == egui::Key::Num9);
        let tecla_shift_a = teclas
            .iter()
            .any(|(k, m)| *k == egui::Key::A && m.ctrl && m.shift);
        let tecla_f9 = teclas.iter().any(|(k, _)| *k == egui::Key::F9);

        // Repinta para garantir que atalhos pressionados tenham efeito imediato.
        if !teclas.is_empty() || scroll_delta.abs() > 0.5 {
            ctx.request_repaint();
        }

        let mut fechar: Option<usize> = None;
        let mut pin_toggle: Option<usize> = None;
        let mut dup_menu: Option<usize> = None;
        let mut close_others: Option<usize> = None;
        let mut close_right: Option<usize> = None;
        let mut zoom_cmd: Option<i32> = None;
        let mut zoom_reset = false;
        let mut nova_normal = ctrl && tecla_t;
        let mut nova_privada = tecla_n;
        let mut ir_para: Option<String> = None;
        let mut toggle_fav: Option<String> = None;
        let mut ciclar: Option<i32> = None;
        let mut reabrir_fechada = false;
        let mut ciclar_ant = false;
        let mut ciclar_prox = false;
        let mut focar_hist = false;
        let mut focar_dl = false;
        let mut fav_atual = false;
        let mut buscar_pagina = false;
        let mut tela_cheia = false;
        let mut devtools = false;
        let mut ir_aba: Option<usize> = None;
        let mut duplicar_aba = false;
        let mut abrir_tabs_mgr = false;
        let mut alternar_leitura = false;

        if ctrl && !self.manager.is_empty() {
            let idx = self.manager.ativo();
            if mais {
                self.manager.zoom_passos(idx, 1);
            } else if menos {
                self.manager.zoom_passos(idx, -1);
            } else if zero {
                self.manager.aplicar_zoom(idx, 1.0);
            } else if tecla_w {
                fechar = Some(idx);
            } else if tecla_tab {
                ciclar = Some(1);
            } else if tecla_shift_tab {
                ciclar_ant = true;
            } else if tecla_pageup {
                ciclar_ant = true;
            } else if tecla_pagedown {
                ciclar_prox = true;
            } else if tecla_l {
                self.focus_addr = true;
            } else if tecla_alt_d {
                self.focus_addr = true;
            } else if tecla_d {
                fav_atual = true;
            } else if tecla_h {
                focar_hist = true;
            } else if tecla_j {
                focar_dl = true;
            } else if tecla_f {
                buscar_pagina = true;
            } else if tecla_1 {
                ir_aba = Some(0);
            } else if tecla_2 {
                ir_aba = Some(1);
            } else if tecla_3 {
                ir_aba = Some(2);
            } else if tecla_4 {
                ir_aba = Some(3);
            } else if tecla_5 {
                ir_aba = Some(4);
            } else if tecla_6 {
                ir_aba = Some(5);
            } else if tecla_7 {
                ir_aba = Some(6);
            } else if tecla_8 {
                ir_aba = Some(7);
            } else if tecla_9 {
                ir_aba = Some(self.manager.len().saturating_sub(1));
            }
        }
        if tecla_shift_t {
            reabrir_fechada = true;
        }
        if tecla_shift_d {
            duplicar_aba = true;
        }
        if tecla_shift_a {
            abrir_tabs_mgr = true;
        }
        if tecla_f9 {
            alternar_leitura = true;
        }

        let perfil_ativo = self.manager.active_profile();
        // Snapshot único do nav por frame (um lock em vez de um por aba/widget).
        let nav_snap = {
            let shared = self.manager.shared();
            let v = shared.lock().unwrap().nav.clone();
            v
        };
        let titulos: Vec<String> = (0..self.manager.len())
            .map(|i| {
                let tab = &self.manager.tabs()[i];
                match nav_snap.get(&tab.id) {
                    Some(info) if !info.title.is_empty() => info.title.clone(),
                    Some(info) if !info.url.is_empty() => info.url.clone(),
                    _ => match tab.profile {
                        Profile::Private => "Nova aba privada".to_string(),
                        Profile::Normal => "Nova aba".to_string(),
                    },
                }
            })
            .collect();
        let (url_ativa_snap, carregando_snap) = if self.manager.is_empty() {
            (String::new(), false)
        } else {
            let id = self.manager.tabs()[self.manager.ativo()].id.clone();
            match nav_snap.get(&id) {
                Some(info) => (info.url.clone(), info.loading),
                None => (String::new(), false),
            }
        };

        egui::TopBottomPanel::top("chrome").show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (i, titulo) in titulos.iter().enumerate() {
                    let privado = self.manager.tabs()[i].profile.is_private();
                    let suspensa = !self.manager.tabs()[i].alive();
                    let ativo = i == self.manager.ativo();
                    // Indicador de carregamento na aba.
                    let carregando = {
                        let shared = self.manager.shared();
                        let s = shared.lock().unwrap();
                        s.nav
                            .get(&self.manager.tabs()[i].id)
                            .map(|n| n.loading)
                            .unwrap_or(false)
                    };
                    let spin = if carregando { "🔄 " } else { "" };
                    let mut rotulo = if privado {
                        format!("{spin}🕶 {titulo}")
                    } else {
                        format!("{spin}{titulo}")
                    };
                    if suspensa {
                        rotulo.push_str(" (suspensa)");
                    }
                    if self.manager.tabs()[i].pinned {
                        rotulo = format!("📌 {rotulo}");
                    }
                    // Fundo estilo Brave: barra separadora + destaque da aba ativa.
                    egui::Frame::new()
                        .fill(if ativo {
                            ui.style().visuals.selection.bg_fill
                        } else {
                            ui.style().visuals.widgets.inactive.bg_fill
                        })
                        .inner_margin(egui::Margin::same(6))
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            ui.style().visuals.widgets.inactive.bg_stroke.color,
                        ))
                        .show(ui, |ui| {
                            let resp = ui.selectable_label(ativo, rotulo);
                            if resp.clicked() {
                                ciclar = Some(i as i32 - self.manager.ativo() as i32);
                            }
                            let esta_fixada = self.manager.tabs()[i].pinned;
                            resp.context_menu(|ui| {
                                if ui
                                    .button(if esta_fixada {
                                        "Desafixar aba"
                                    } else {
                                        "Fixar aba"
                                    })
                                    .clicked()
                                {
                                    pin_toggle = Some(i);
                                    ui.close();
                                }
                                if ui.button("Duplicar aba").clicked() {
                                    dup_menu = Some(i);
                                    ui.close();
                                }
                                if ui.button("Fechar outras abas").clicked() {
                                    close_others = Some(i);
                                    ui.close();
                                }
                                if ui.button("Fechar abas à direita").clicked() {
                                    close_right = Some(i);
                                    ui.close();
                                }
                            });
                        });
                    if ui.button("×").clicked() {
                        fechar = Some(i);
                    }
                }
                if ui.button("+").clicked() {
                    nova_normal = true;
                }
                if ui
                    .button("📋")
                    .on_hover_text("Duplicar aba (Ctrl+Shift+D)")
                    .clicked()
                {
                    duplicar_aba = true;
                }
                if ui.button("🕶 privada").clicked() {
                    nova_privada = true;
                }
            });
            ui.horizontal(|ui| {
                if !self.manager.is_empty() {
                    let idx = self.manager.ativo();
                    if ui.button("◀").clicked() {
                        if let Some(wv) = self.manager.wv_of(idx) {
                            let _ = wv.go_back();
                        }
                    }
                    if ui.button("▶").clicked() {
                        if let Some(wv) = self.manager.wv_of(idx) {
                            let _ = wv.go_forward();
                        }
                    }
                    if ui.button("⟳").clicked() {
                        if let Some(wv) = self.manager.wv_of(idx) {
                            let _ = wv.reload();
                        }
                    }
                    if ui.button("🏠").on_hover_text("Página inicial").clicked() {
                        if !self.manager.is_empty() {
                            let idx = self.manager.ativo();
                            // Se houver home_page configurada, navega para ela;
                            // senão recarrega a aba atual na home (about:blank).
                            let url = {
                                let s = crate::settings::Settings::load(&self.store);
                                if s.home_page.is_empty() {
                                    let _ = self.manager.tabs()[idx]
                                        .wv
                                        .as_ref()
                                        .and_then(|w| w.load_url("about:blank").ok());
                                    String::new()
                                } else {
                                    s.home_page
                                }
                            };
                            if !url.is_empty() {
                                self.manager.navegar(idx, &url);
                            }
                        }
                    }
                    ui.separator();
                    if ui
                        .button("-")
                        .on_hover_text("Diminuir zoom (Ctrl+-)")
                        .clicked()
                    {
                        zoom_cmd = Some(-1);
                    }
                    let pct = format!("{:.0}%", self.manager.tabs()[idx].zoom * 100.0);
                    if ui
                        .button(&pct)
                        .on_hover_text("Redefinir zoom (Ctrl+0)")
                        .clicked()
                    {
                        zoom_reset = true;
                    }
                    if ui
                        .button("+")
                        .on_hover_text("Aumentar zoom (Ctrl++)")
                        .clicked()
                    {
                        zoom_cmd = Some(1);
                    }
                    ui.separator();
                    // Botão do Prism Shields (abre o painel com stats reais da sessão).
                    {
                        let (seen, blocked, _) = self.stats.snapshot(perfil_ativo);
                        if ui
                            .button(format!("🛡 {blocked} bloqueados / {seen} vistos"))
                            .on_hover_text("Prism Shields")
                            .clicked()
                        {
                            self.show_shields = !self.show_shields;
                        }
                    }
                    ui.separator();
                    // Barra de progresso de carregamento da aba ativa.
                    {
                        let id = self.manager.tabs()[idx].id.clone();
                        let shared = self.manager.shared();
                        let s = shared.lock().unwrap();
                        let prog = s
                            .nav
                            .get(&id)
                            .map(|i| i.progress.clamp(0.0, 1.0))
                            .unwrap_or(0.0);
                        if prog > 0.0 && prog < 1.0 {
                            ui.add(egui::ProgressBar::new(prog).desired_width(120.0));
                        } else if prog >= 1.0 {
                            ui.label("✓");
                        }
                    }
                    ui.separator();
                }
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.addr)
                        .hint_text("Buscar no Google ou digitar endereço")
                        .desired_width(f32::INFINITY),
                );
                if resp.clicked() {
                    // Clique na barra: além do foco do egui, reacende o foco
                    // da janela do Prism (o teclado pode estar com a WebView filha).
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    resp.request_focus();
                    self.addr_hold = true;
                    log("addr clicado");
                }
                if resp.gained_focus() {
                    self.addr_hold = true;
                    log("addr ganhou foco");
                }
                if resp.lost_focus() {
                    self.addr_hold = false;
                    log(&format!("addr perdeu foco (texto={:?})", self.addr));
                }
                if self.focus_addr {
                    resp.request_focus();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    self.addr_hold = true;
                    self.focus_addr = false;
                }
                // addr_hold protege a digitação mesmo se has_focus piscar por
                // um frame (a sincronização de URL não pode atropelar o texto).
                let editing = resp.has_focus() || self.addr_hold;
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ir_para = Some(self.addr.clone());
                }
                if ui.button("Ir").clicked() {
                    ir_para = Some(self.addr.clone());
                }
                let url = url_ativa_snap.clone();
                // Indicador de segurança HTTPS (cadeado).
                let seguro = url.starts_with("https://");
                let cadeado = if seguro { "🔒" } else { "⚠" };
                ui.label(cadeado);
                if perfil_ativo.is_private() {
                    // Favorito de aba privada NUNCA toca a sessão normal.
                    ui.add_enabled(false, egui::Button::new("☆"))
                        .on_hover_text("Favoritos indisponíveis em aba privada");
                } else {
                    let eh_fav = self.store.is_bookmarked(Profile::Normal, &url);
                    if ui
                        .button(if eh_fav { "★" } else { "☆" })
                        .on_hover_text("Favoritar")
                        .clicked()
                    {
                        if url::validate_navigation_url(&url) {
                            toggle_fav = Some(url.clone());
                        }
                    }
                }
                if ui.checkbox(&mut self.show_hist, "Histórico").clicked() {}
                if ui.checkbox(&mut self.show_fav, "Favoritos").clicked() {}
                if ui.checkbox(&mut self.show_downloads, "Downloads").clicked() {}
                if ui.checkbox(&mut self.show_perms, "Permissões").clicked() {}
                if ui.button("⚙").on_hover_text("Configurações").clicked() {
                    self.show_settings = !self.show_settings;
                }
                if ui
                    .button("Tarefas")
                    .on_hover_text("Gerenciador de tarefas")
                    .clicked()
                {
                    self.show_tasks = !self.show_tasks;
                }
                if !editing && !url.is_empty() {
                    self.addr = url;
                }
            });
        });

        // ---- Barra de favoritos (bookmarks bar) ----
        if self.show_bookmarks_bar && !perfil_ativo.is_private() {
            egui::TopBottomPanel::top("bookmarks_bar").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let favs = self.favoritos_cache();
                    let raiz: Vec<&crate::storage::Entry> =
                        favs.iter().filter(|e| e.folder.is_empty()).collect();
                    for e in raiz {
                        let rotulo = if e.title.is_empty() {
                            e.url.clone()
                        } else {
                            e.title.clone()
                        };
                        let btn = egui::Button::new(rotulo).small();
                        if ui.add(btn).on_hover_text(&e.url).clicked() {
                            ir_para = Some(e.url.clone());
                        }
                        ui.separator();
                    }
                });
            });
        }

        let mut apagar_hist: Option<String> = None;
        if self.show_hist {
            egui::SidePanel::left("hist").resizable(true).default_width(300.0).show(ctx, |ui| {
                ui.heading("Histórico");
                if perfil_ativo.is_private() {
                    ui.label("Aba privada: nada é salvo (histórico do perfil fica na sessão normal).");
                }
                ui.add(egui::TextEdit::singleline(&mut self.hist_query).hint_text("Buscar no histórico…"));
                let hist = self.historico_cache(perfil_ativo);
                let q = self.hist_query.trim().to_ascii_lowercase();
                // Agrupa por data (dd/mm/yyyy).
                let mut por_data: std::collections::BTreeMap<String, Vec<&crate::storage::Entry>> = std::collections::BTreeMap::new();
                for e in &hist {
                    if !q.is_empty()
                        && !e.url.to_ascii_lowercase().contains(&q)
                        && !e.title.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    let chave = if e.ts > 0 {
                        let system_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(e.ts as u64);
                        let dt: chrono::DateTime<chrono::Utc> = chrono::DateTime::from(system_time);
                        let local = dt.with_timezone(&chrono::Local);
                        local.format("%d/%m/%Y").to_string()
                    } else {
                        "Sem data".to_string()
                    };
                    por_data.entry(chave).or_default().push(e);
                }
                // Mostra do mais recente para o mais antigo.
                for (data, entradas) in por_data.into_iter().rev() {
                    ui.collapsing(format!("📅 {}", data), |ui| {
                        for e in entradas {
                            ui.horizontal(|ui| {
                                let rotulo = if e.title.is_empty() { e.url.clone() } else { e.title.clone() };
                                let quando = if e.ts > 0 {
                                    let system_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(e.ts as u64);
                                    let dt: chrono::DateTime<chrono::Utc> = chrono::DateTime::from(system_time);
                                    let local = dt.with_timezone(&chrono::Local);
                                    local.format("%H:%M").to_string()
                                } else {
                                    String::new()
                                };
                                let txt = if quando.is_empty() { rotulo.clone() } else { format!("{}  {}", rotulo, quando) };
                                if ui.button(format!("{txt}\n{}", e.url)).clicked() {
                                    ir_para = Some(e.url.clone());
                                }
                                if ui.button("×").on_hover_text("Apagar esta entrada").clicked() {
                                    apagar_hist = Some(e.url.clone());
                                }
                            });
                        }
                    });
                }
                if ui.add_enabled(!perfil_ativo.is_private(), egui::Button::new("Limpar histórico")).clicked() {
                    if let Err(e) = self.store.clear_history(perfil_ativo) {
                        log(&format!("limpar histórico: {e}"));
                    }
                }
                if ui.add_enabled(!perfil_ativo.is_private(), egui::Button::new("Limpar downloads")).clicked() {
                    let dls = self.store.list_downloads(perfil_ativo).unwrap_or_default();
                    for d in &dls {
                        let _ = self.store.delete_download(perfil_ativo, d.id);
                    }
                }
                if ui.add_enabled(!perfil_ativo.is_private(), egui::Button::new("Exportar sessão")).clicked() {
                    let abertas: Vec<SessionTab> = (0..self.manager.len())
                        .filter_map(|i| {
                            let t = &self.manager.tabs()[i];
                            if t.profile.is_private() || t.is_start { return None; }
                            let u = self.manager.url_de(i);
                            if url::validate_navigation_url(&u) {
                                Some(SessionTab {
                                    title: self.manager.titulo(i),
                                    url: u,
                                    pinned: t.pinned,
                                })
                            } else { None }
                        })
                        .collect();
                    if !abertas.is_empty() {
                        if let Ok(json) = serde_json::to_string(&abertas) {
                            if let Err(e) = self.store.save_session(Profile::Normal, &json) {
                                log(&format!("exportar sessão: {e}"));
                            } else {
                                log(&format!("sessão exportada: {} abas", abertas.len()));
                            }
                        }
                    }
                }
            });
        }
        if self.show_tabs_mgr {
            let mut fechar_tabs: Vec<usize> = Vec::new();
            let mut ativar_tab: Option<usize> = None;
            let mut duplicar_tab: Option<usize> = None;
            egui::Window::new("Gerenciador de abas")
                .open(&mut self.show_tabs_mgr)
                .default_size([420.0, 500.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Buscar abas:");
                        ui.text_edit_singleline(&mut self.tabs_mgr_query);
                    });
                    let q = self.tabs_mgr_query.trim().to_ascii_lowercase();
                    let tabs = self.manager.tabs();
                    let ativo = self.manager.ativo();
                    let mut exibidas: Vec<usize> = (0..tabs.len())
                        .filter(|&i| {
                            let t = &tabs[i];
                            q.is_empty()
                                || t.id.to_ascii_lowercase().contains(&q)
                                || self.manager.titulo(i).to_ascii_lowercase().contains(&q)
                                || self.manager.url_de(i).to_ascii_lowercase().contains(&q)
                        })
                        .collect();
                    exibidas.sort_unstable();
                    if exibidas.is_empty() {
                        ui.label("Nenhuma aba encontrada.");
                    }
                    for i in &exibidas {
                        let ii = *i;
                        let t = &tabs[ii];
                        let privado = t.profile.is_private();
                        let suspensa = !t.alive();
                        let carregando = {
                            let shared = self.manager.shared();
                            let s = shared.lock().unwrap();
                            s.nav.get(&t.id).map(|n| n.loading).unwrap_or(false)
                        };
                        let spin = if carregando { "🔄 " } else { "" };
                        let rotulo = self.manager.titulo(ii);
                        let titulo_exib = format!("{spin}{}", rotulo);
                        let ativa = ii == ativo;
                        ui.horizontal(|ui| {
                            if ui.selectable_label(ativa, &titulo_exib).clicked() {
                                ativar_tab = Some(ii);
                            }
                            if privado {
                                ui.label("🕶");
                            }
                            if suspensa {
                                ui.label("zzz");
                            }
                            if ui.button("×").on_hover_text("Fechar esta aba").clicked() {
                                fechar_tabs.push(ii);
                            }
                            if ui.button("📋").on_hover_text("Duplicar").clicked() {
                                duplicar_tab = Some(ii);
                            }
                            let url_curto = if self.manager.url_de(ii).len() > 60 {
                                format!("{}…", &self.manager.url_de(ii)[..57])
                            } else {
                                self.manager.url_de(ii)
                            };
                            ui.label(
                                egui::RichText::new(url_curto)
                                    .small()
                                    .color(egui::Color32::GRAY),
                            );
                        });
                    }
                    if exibidas.is_empty() {
                        ui.label("Nenhuma aba encontrada.");
                    }
                });
            if let Some(i) = ativar_tab {
                self.manager.activate(frame, i);
                self.show_tabs_mgr = false;
                self.ultimo_rect = None;
            }
            if let Some(i) = duplicar_tab {
                let u = self.manager.url_de(i);
                if url::validate_navigation_url(&u) {
                    let perfil = self.manager.tabs()[i].profile;
                    let d2 = self.manager.create(frame, perfil, Destino::Url(u.clone()));
                    self.manager.activate(frame, d2);
                    self.show_tabs_mgr = false;
                    self.ultimo_rect = None;
                }
            }
            // Fecha em ordem reversa para não invalidar índices.
            fechar_tabs.sort_unstable();
            let tem_fechamentos = !fechar_tabs.is_empty();
            for i in fechar_tabs.into_iter().rev() {
                if i < self.manager.len() {
                    if let Some(t) = self.manager.tabs().get(i) {
                        let u = self.manager.url_de(i);
                        if url::validate_navigation_url(&u) && !t.is_start {
                            self.closed_tabs
                                .push((u, self.manager.titulo(i), t.profile));
                            if self.closed_tabs.len() > 10 {
                                self.closed_tabs.remove(0);
                            }
                        }
                    }
                    self.manager.close(frame, i);
                }
            }
            if tem_fechamentos {
                self.ultimo_rect = None;
            }
        }
        if let Some(u) = apagar_hist {
            if let Err(e) = self.store.delete_history_url(perfil_ativo, &u) {
                log(&format!("apagar histórico: {e}"));
            }
        }
        let mut exportar_favs = false;
        let mut importar_favs = false;
        if self.show_fav {
            egui::SidePanel::right("fav")
                .resizable(true)
                .default_width(300.0)
                .show(ctx, |ui| {
                    ui.heading("Favoritos");
                    if perfil_ativo.is_private() {
                        ui.label("Aba privada: favoritos normais não são acessados aqui.");
                    }
                    let favs = if perfil_ativo.is_private() {
                        Vec::new()
                    } else {
                        self.favoritos_cache()
                    };
                    let mut pastas: Vec<String> = vec![String::new()];
                    for e in &favs {
                        if !pastas.contains(&e.folder) {
                            pastas.push(e.folder.clone());
                        }
                    }
                    for f in self.extra_folders.clone() {
                        if !pastas.contains(&f) {
                            pastas.push(f);
                        }
                    }
                    egui::ComboBox::from_label("Favoritar em")
                        .selected_text(if self.fav_folder.is_empty() {
                            "Raiz".to_string()
                        } else {
                            self.fav_folder.clone()
                        })
                        .show_ui(ui, |ui| {
                            for p in &pastas {
                                let nome = if p.is_empty() {
                                    "Raiz".to_string()
                                } else {
                                    p.clone()
                                };
                                ui.selectable_value(&mut self.fav_folder, p.clone(), nome);
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.fav_new_folder)
                                .hint_text("Nome da pasta…"),
                        );
                        if ui.button("Nova pasta").clicked() {
                            let nome = self.fav_new_folder.trim().to_string();
                            if !nome.is_empty() && !self.extra_folders.contains(&nome) {
                                self.extra_folders.push(nome.clone());
                                self.fav_folder = nome;
                                self.fav_new_folder.clear();
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !perfil_ativo.is_private(),
                                egui::Button::new("Exportar HTML"),
                            )
                            .clicked()
                        {
                            exportar_favs = true;
                        }
                        if ui
                            .add_enabled(
                                !perfil_ativo.is_private(),
                                egui::Button::new("Importar HTML"),
                            )
                            .clicked()
                        {
                            importar_favs = true;
                        }
                    });
                    let mut pasta_atual: Option<&str> = None;
                    for e in &favs {
                        let pasta = e.folder.as_str();
                        if pasta_atual != Some(pasta) {
                            ui.label(
                                egui::RichText::new(if pasta.is_empty() { "Raiz" } else { pasta })
                                    .strong(),
                            );
                            pasta_atual = Some(pasta);
                        }
                        let rotulo = if e.title.is_empty() {
                            e.url.clone()
                        } else {
                            e.title.clone()
                        };
                        if ui.button(format!("{rotulo}\n{}", e.url)).clicked() {
                            ir_para = Some(e.url.clone());
                        }
                    }
                });
        }

        // ---- Configurações ----
        let mut settings_changed = false;
        if self.show_settings {
            egui::Window::new("Configurações")
                .open(&mut self.show_settings)
                .show(ctx, |ui| {
                    ui.label("Busca");
                    egui::ComboBox::from_id_salt("search_engine")
                        .selected_text(match self.settings.search_engine.as_str() {
                            "google" => "Google",
                            "ddg" => "DuckDuckGo",
                            "bing" => "Bing",
                            "custom" => "Personalizada",
                            _ => "Brave Search",
                        })
                        .show_ui(ui, |ui| {
                            settings_changed |= ui
                                .selectable_value(
                                    &mut self.settings.search_engine,
                                    "brave".to_string(),
                                    "Brave Search",
                                )
                                .changed();
                            settings_changed |= ui
                                .selectable_value(
                                    &mut self.settings.search_engine,
                                    "google".to_string(),
                                    "Google",
                                )
                                .changed();
                            settings_changed |= ui
                                .selectable_value(
                                    &mut self.settings.search_engine,
                                    "ddg".to_string(),
                                    "DuckDuckGo",
                                )
                                .changed();
                            settings_changed |= ui
                                .selectable_value(
                                    &mut self.settings.search_engine,
                                    "bing".to_string(),
                                    "Bing",
                                )
                                .changed();
                            settings_changed |= ui
                                .selectable_value(
                                    &mut self.settings.search_engine,
                                    "custom".to_string(),
                                    "Personalizada",
                                )
                                .changed();
                        });
                    if self.settings.search_engine == "custom" {
                        ui.label("URL do seu mecanismo (use {query} no lugar do termo)");
                        settings_changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut self.settings.search_custom_url)
                                    .hint_text("https://exemplo.com/busca?q={query}")
                                    .desired_width(340.0),
                            )
                            .changed();
                    }
                    ui.label("Página inicial (vazio = página interna; ou cole uma URL)");
                    settings_changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.settings.home_page)
                                .desired_width(320.0),
                        )
                        .changed();
                    settings_changed |= ui
                        .checkbox(
                            &mut self.settings.restore_session,
                            "Restaurar sessão anterior ao abrir",
                        )
                        .changed();
                    settings_changed |= ui
                        .checkbox(
                            &mut self.settings.home_show_clock,
                            "Mostrar relógio na Home",
                        )
                        .changed();
                    settings_changed |= ui
                        .checkbox(
                            &mut self.settings.home_show_recents,
                            "Mostrar recentes na Home",
                        )
                        .changed();
                    ui.label("Máximo de abas vivas em memória");
                    settings_changed |= ui
                        .add(egui::DragValue::new(&mut self.settings.max_alive_tabs).range(2..=20))
                        .changed();
                    ui.label("Pasta de downloads (vazio = Downloads do usuário)");
                    ui.label(&*self.settings.download_dir.clone());
                    if ui.button("Escolher pasta…").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .set_title("Pasta de downloads")
                            .pick_folder()
                        {
                            self.settings.download_dir = p.to_string_lossy().into_owned();
                            settings_changed = true;
                        }
                    }
                    if ui.button("Usar padrão (Downloads)").clicked() {
                        self.settings.download_dir.clear();
                        settings_changed = true;
                    }
                    ui.separator();
                    ui.label("Tema da interface");
                    egui::ComboBox::from_id_salt("theme")
                        .selected_text(match self.settings.theme.as_str() {
                            "light" => "Claro",
                            "graphite" => "Grafite",
                            _ => "Escuro",
                        })
                        .show_ui(ui, |ui| {
                            settings_changed |= ui
                                .selectable_value(
                                    &mut self.settings.theme,
                                    "dark".to_string(),
                                    "Escuro",
                                )
                                .changed();
                            settings_changed |= ui
                                .selectable_value(
                                    &mut self.settings.theme,
                                    "light".to_string(),
                                    "Claro",
                                )
                                .changed();
                            settings_changed |= ui
                                .selectable_value(
                                    &mut self.settings.theme,
                                    "graphite".to_string(),
                                    "Grafite",
                                )
                                .changed();
                        });
                    ui.separator();
                    ui.label("Privacidade");
                    settings_changed |= ui
                        .checkbox(&mut self.settings.dnt, "Enviar 'Do Not Track' (DNT)")
                        .changed();
                    settings_changed |= ui
                        .checkbox(
                            &mut self.settings.block_third_party_cookies,
                            "Bloquear cookies de terceiros",
                        )
                        .changed();
                    settings_changed |= ui
                        .checkbox(
                            &mut self.settings.show_bookmarks_bar,
                            "Mostrar barra de favoritos",
                        )
                        .changed();
                });
        }
        if settings_changed {
            if let Err(e) = self.settings.save(&self.store) {
                log(&format!("salvar configurações: {e}"));
            } else {
                self.manager
                    .set_search_engine(self.settings.search_engine.clone());
                self.manager
                    .set_search_custom(self.settings.search_custom_url.clone());
                self.manager.set_dnt(self.settings.dnt);
                self.manager
                    .set_block_third_party_cookies(self.settings.block_third_party_cookies);
                self.manager.set_home_flags(
                    self.settings.home_show_clock,
                    self.settings.home_show_recents,
                );
                self.manager.set_max_alive(self.settings.max_alive_tabs);
                self.manager
                    .set_download_dir(self.settings.download_dir.clone());
                self.dnt = self.settings.dnt;
                self.block_third_party_cookies = self.settings.block_third_party_cookies;
                self.show_bookmarks_bar = self.settings.show_bookmarks_bar;
                log("configurações salvas");
            }
        }

        // ---- Prism Shields ----
        let mut alternar_excecao_site = false;
        let mut baixar_lista: Option<(String, String)> = None;
        let mut lista_toggle: Option<(i64, bool)> = None;
        let mut lista_apagar: Option<i64> = None;
        if self.show_shields {
            let (seen, blocked, avg_us) = self.stats.snapshot(perfil_ativo);
            let host_atual = permissions::host_of(&url_ativa_snap);
            let excecoes = self.store.shields_exceptions().unwrap_or_default();
            let site_excecao = !host_atual.is_empty() && excecoes.contains(&host_atual);
            let total_regras = self.shields_filter.engine.read().unwrap().rule_count();
            let listas = self.store.list_filter_lists().unwrap_or_default();
            egui::Window::new("Prism Shields")
                .open(&mut self.show_shields)
                .show(ctx, |ui| {
                    ui.label(format!("Site atual: {}", if host_atual.is_empty() { "—" } else { &host_atual }));
                    ui.label(format!(
                        "Requisições verificadas: {seen} · bloqueadas: {blocked} ({avg_us:.0}µs/decisão)"
                    ));
                    ui.label(format!("Regras carregadas: {total_regras}"));
                    if ui
                        .button(if site_excecao {
                            "Reativar proteção neste site"
                        } else {
                            "Desativar proteção neste site"
                        })
                        .clicked()
                    {
                        alternar_excecao_site = true;
                    }
                    ui.separator();
                    ui.heading("Listas de filtros");
                    if listas.is_empty() {
                        ui.label("Nenhuma lista baixada ainda (só domínios de teste bloqueiam).");
                    }
                    for m in &listas {
                        ui.horizontal(|ui| {
                            let mut en = m.enabled;
                            if ui.checkbox(&mut en, "").changed() {
                                lista_toggle = Some((m.id, en));
                            }
                            ui.label(format!("{} ({} regras)", m.name, m.rule_count));
                            if ui.button("Apagar").clicked() {
                                lista_apagar = Some(m.id);
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Baixar EasyList").clicked() {
                            baixar_lista = Some((
                                "EasyList".to_string(),
                                "https://easylist.to/easylist/easylist.txt".to_string(),
                            ));
                        }
                        if ui.button("Baixar EasyPrivacy").clicked() {
                            baixar_lista = Some((
                                "EasyPrivacy".to_string(),
                                "https://easylist.to/easylist/easyprivacy.txt".to_string(),
                            ));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.shield_custom_url)
                                .hint_text("URL de lista personalizada")
                                .desired_width(260.0),
                        );
                        if ui.button("Baixar").clicked() {
                            let u = self.shield_custom_url.trim().to_string();
                            if !u.is_empty() {
                                baixar_lista = Some(("Personalizada".to_string(), u));
                            }
                        }
                    });
                });
        }
        if alternar_excecao_site {
            let host = permissions::host_of(&url_ativa_snap);
            if !host.is_empty() {
                let excs = self.store.shields_exceptions().unwrap_or_default();
                let res = if excs.contains(&host) {
                    self.store.remove_shields_exception(&host)
                } else {
                    self.store.add_shields_exception(&host)
                };
                match res {
                    Ok(()) => {
                        self.recarregar_shields();
                        log(&format!("Shields: exceção alternada para {host}"));
                    }
                    Err(e) => log(&format!("Shields exceção: {e}")),
                }
            }
        }
        if let Some((id, en)) = lista_toggle {
            if let Err(e) = self.store.set_filter_enabled(id, en) {
                log(&format!("lista toggle: {e}"));
            } else {
                self.recarregar_shields();
            }
        }
        if let Some(id) = lista_apagar {
            if let Ok(metas) = self.store.list_filter_lists() {
                if let Some(m) = metas.iter().find(|m| m.id == id) {
                    let _ = std::fs::remove_file(&m.path);
                }
            }
            if let Err(e) = self.store.delete_filter_list(id) {
                log(&format!("apagar lista: {e}"));
            } else {
                self.recarregar_shields();
            }
        }
        if let Some((nome, url)) = baixar_lista {
            self.baixar_lista(&nome, &url);
        }

        // ---- Downloads ----
        let mut abrir_pasta: Option<String> = None;
        let mut remover_dl: Option<i64> = None;
        if self.show_downloads {
            let lista: Vec<storage::DownloadEntry> = if perfil_ativo.is_private() {
                let shared = self.manager.shared();
                let v = shared
                    .lock()
                    .unwrap()
                    .session_downloads
                    .iter()
                    .filter(|d| d.profile == "private")
                    .cloned()
                    .collect();
                v
            } else {
                self.store
                    .list_downloads(Profile::Normal)
                    .unwrap_or_default()
            };
            egui::Window::new("Downloads")
                .open(&mut self.show_downloads)
                .show(ctx, |ui| {
                    if perfil_ativo.is_private() {
                        ui.label("Downloads desta sessão privada (não persistidos).");
                    }
                    if lista.is_empty() {
                        ui.label("Nenhum download.");
                    }
                    for d in &lista {
                        ui.horizontal(|ui| {
                            let icone = match d.state.as_str() {
                                "completed" => "⬇",
                                "failed" => "✖",
                                _ => "…",
                            };
                            ui.label(format!(
                                "{icone} {}{}",
                                d.filename,
                                if d.dangerous { " ⚠" } else { "" }
                            ));
                            if ui.button("Pasta").clicked() {
                                abrir_pasta = Some(d.path.clone());
                            }
                            if ui.button("Copiar endereço").clicked() {
                                ui.ctx().copy_text(d.url.clone());
                            }
                            if ui.button("Remover").clicked() {
                                remover_dl = Some(d.id);
                            }
                        });
                        ui.label(egui::RichText::new(format!("{} · {}", d.state, d.path)).small());
                    }
                });
        }
        if let Some(path) = abrir_pasta {
            match std::process::Command::new("explorer")
                .args(["/select,", &path])
                .spawn()
            {
                Ok(_) => {}
                Err(e) => log(&format!("abrir pasta: {e}")),
            }
        }
        if let Some(id) = remover_dl {
            if perfil_ativo.is_private() {
                let shared = self.manager.shared();
                shared
                    .lock()
                    .unwrap()
                    .session_downloads
                    .retain(|d| d.id != id);
            } else {
                if let Err(e) = self.store.delete_download(Profile::Normal, id) {
                    log(&format!("remover download: {e}"));
                }
                let shared = self.manager.shared();
                shared
                    .lock()
                    .unwrap()
                    .session_downloads
                    .retain(|d| d.id != id);
            }
        }

        // ---- Permissões ----
        let mut decidir_perm: Option<(permissions::PendingPermission, bool)> = None;
        let mut revogar_perm: Option<(String, String)> = None;
        if self.show_perms {
            let pendentes: Vec<permissions::PendingPermission> = {
                let shared = self.manager.shared();
                let v = shared.lock().unwrap().pending_permissions.clone();
                v
            };
            let salvas = self
                .store
                .list_permissions(perfil_ativo)
                .unwrap_or_default();
            egui::Window::new("Permissões").open(&mut self.show_perms).show(ctx, |ui| {
                ui.heading("Pedidos pendentes");
                ui.label("Pedidos sem decisão são negados. Permitir salva a decisão para este site (sessão, se privado).");
                if pendentes.is_empty() {
                    ui.label("(nenhum)");
                }
                for p in &pendentes {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} · {} · {:?}", p.host, p.kind, p.profile));
                        if ui.button("Permitir neste site").clicked() {
                            decidir_perm = Some((p.clone(), true));
                        }
                        if ui.button("Bloquear").clicked() {
                            decidir_perm = Some((p.clone(), false));
                        }
                    });
                }
                ui.separator();
                ui.heading("Decisões salvas");
                if perfil_ativo.is_private() {
                    ui.label("(somente desta sessão)");
                }
                if salvas.is_empty() {
                    ui.label("(nenhuma)");
                }
                for s in &salvas {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} · {} · {}", s.host, s.kind, if s.allow { "permitido" } else { "bloqueado" }));
                        if ui.button("Revogar").clicked() {
                            revogar_perm = Some((s.host.clone(), s.kind.clone()));
                        }
                    });
                }
            });
        }
        if let Some((p, allow)) = decidir_perm {
            if let Err(e) = self
                .store
                .set_permission(p.profile, &p.host, &p.kind, allow)
            {
                log(&format!("salvar permissão: {e}"));
            } else {
                let shared = self.manager.shared();
                shared
                    .lock()
                    .unwrap()
                    .pending_permissions
                    .retain(|x| x != &p);
                log(&format!(
                    "permissão {} para {} ({})",
                    if allow { "permitida" } else { "bloqueada" },
                    p.host,
                    p.kind
                ));
            }
        }
        if let Some((host, kind)) = revogar_perm {
            if let Err(e) = self.store.delete_permission(perfil_ativo, &host, &kind) {
                log(&format!("revogar permissão: {e}"));
            }
        }

        // ---- Favoritos: exportar/importar (diálogos do sistema) ----
        if exportar_favs {
            match rfd::FileDialog::new()
                .set_title("Exportar favoritos")
                .set_file_name("prism-bookmarks.html")
                .save_file()
            {
                Some(path) => {
                    let favs = self.store.bookmarks(Profile::Normal).unwrap_or_default();
                    let html = storage::export_bookmarks_html(&favs);
                    match std::fs::write(&path, html) {
                        Ok(()) => log(&format!("favoritos exportados para {}", path.display())),
                        Err(e) => log(&format!("exportar favoritos: {e}")),
                    }
                }
                None => {}
            }
        }
        if importar_favs {
            match rfd::FileDialog::new()
                .set_title("Importar favoritos (HTML)")
                .add_filter("HTML", &["html", "htm"])
                .pick_file()
            {
                Some(path) => match std::fs::read_to_string(&path) {
                    Ok(texto) => {
                        let entradas = storage::import_bookmarks_html(&texto);
                        match self.store.import_bookmarks_entries(&entradas) {
                            Ok(n) => {
                                log(&format!("favoritos importados: {n} de {}", path.display()))
                            }
                            Err(e) => log(&format!("importar favoritos: {e}")),
                        }
                    }
                    Err(e) => log(&format!("ler arquivo de favoritos: {e}")),
                },
                None => {}
            }
        }

        // ---- Gerenciador de tarefas ----
        let mut task_activate: Option<usize> = None;
        let mut task_suspend: Option<usize> = None;
        if self.show_tasks {
            let mem_txt = self
                .mem_mb
                .map(|m| format!("{m:.0} MB"))
                .unwrap_or_else(|| "? MB".into());
            egui::Window::new("Gerenciador de tarefas")
                .open(&mut self.show_tasks)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "Processo: mem {mem_txt} · cpu {:.0}% · abas {}/{} vivas",
                        self.cpu_pct,
                        self.manager.alive_count(),
                        self.manager.len()
                    ));
                    ui.label("Métricas por aba do WebView2 não são expostas — só estado real (viva/suspensa).");
                    for i in 0..self.manager.len() {
                        let t = &self.manager.tabs()[i];
                        let titulo = self.manager.titulo(i);
                        ui.horizontal(|ui| {
                            ui.label(format!(
                                "{} · {:?} · {}",
                                titulo,
                                t.profile,
                                if t.alive() { "ativa" } else { "suspensa" }
                            ));
                            if !t.alive() && ui.button("Reativar").clicked() {
                                task_activate = Some(i);
                            }
                            if t.alive() && i != self.manager.ativo() && ui.button("Suspender").clicked() {
                                task_suspend = Some(i);
                            }
                            if ui.button("Fechar").clicked() {
                                fechar = Some(i);
                            }
                        });
                    }
                });
        }
        if let Some(i) = task_activate {
            self.manager.activate(frame, i);
            self.ultimo_rect = None;
        }
        if let Some(i) = task_suspend {
            self.manager.suspend(i);
        }

        // ---- Localizar na página (Ctrl+F, via window.find do Chromium) ----
        let mut find_exec: Option<bool> = None;
        if self.show_find {
            egui::Window::new("Localizar na página")
                .open(&mut self.show_find)
                .show(ctx, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.find_query)
                            .hint_text("Texto para localizar…")
                            .desired_width(280.0),
                    );
                    if self.find_focus_pending {
                        resp.request_focus();
                        self.find_focus_pending = false;
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        find_exec = Some(false);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Anterior").clicked() {
                            find_exec = Some(true);
                        }
                        if ui.button("Próximo").clicked() {
                            find_exec = Some(false);
                        }
                    });
                });
        }
        if let Some(backwards) = find_exec {
            if !self.manager.is_empty() && !self.find_query.is_empty() {
                let idx = self.manager.ativo();
                if let Some(wv) = self.manager.wv_of(idx) {
                    let termo = serde_json::to_string(&self.find_query)
                        .unwrap_or_else(|_| "\"\"".to_string());
                    let js = format!("window.find({termo},false,{backwards},true)");
                    let _ = wv.evaluate_script(&js);
                }
            }
        }

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            let (seen, blocked, avg_us) = self.stats.snapshot(perfil_ativo);
            let carregando = carregando_snap;
            let mem_txt = self.mem_mb.map(|m| format!("{m:.0} MB")).unwrap_or_else(|| "? MB".into());
            ui.label(format!(
                "{}  •  {}  •  vistos={seen} bloqueados={blocked} ({avg_us:.0}µs/req)  •  mem {mem_txt} cpu {:.0}%  •  {}",
                if carregando { "carregando…" } else { "pronto" },
                if perfil_ativo.is_private() { "privada" } else { "normal" },
                self.cpu_pct,
                url_ativa_snap.as_str()
            ));
        });

        if let Some(dir) = zoom_cmd {
            if !self.manager.is_empty() {
                let idx = self.manager.ativo();
                self.manager.zoom_passos(idx, dir);
            }
        }
        // Ctrl + scroll: zoom contínuo.
        if scroll_delta.abs() > 0.5 && !self.manager.is_empty() {
            let idx = self.manager.ativo();
            let passo = if scroll_delta < 0.0 { 1 } else { -1 };
            self.manager.zoom_passos(idx, passo);
        }
        if zoom_reset && !self.manager.is_empty() {
            let idx = self.manager.ativo();
            self.manager.aplicar_zoom(idx, 1.0);
        }
        if let Some(delta) = ciclar {
            if !self.manager.is_empty() {
                let n = self.manager.len() as i32;
                let alvo = ((self.manager.ativo() as i32 + delta).rem_euclid(n)) as usize;
                self.manager.activate(frame, alvo);
                self.ultimo_rect = None;
            }
        }
        if let Some(i) = pin_toggle {
            self.manager.toggle_pinned(i);
            self.ultimo_rect = None;
        }
        if let Some(i) = dup_menu {
            let u = self.manager.url_de(i);
            if url::validate_navigation_url(&u) {
                let perfil = self.manager.tabs()[i].profile;
                let nidx = self.manager.create(frame, perfil, Destino::Url(u));
                if self.manager.tabs()[i].pinned {
                    self.manager.set_pinned(nidx, true);
                }
                self.manager.activate(frame, nidx);
                self.ultimo_rect = None;
            }
        }
        if let Some(alvo) = close_others {
            let alvos: Vec<usize> = (0..self.manager.len()).filter(|&j| j != alvo).collect();
            for j in alvos.into_iter().rev() {
                if let Some(t) = self.manager.tabs().get(j) {
                    let u = self.manager.url_de(j);
                    if url::validate_navigation_url(&u) && !t.is_start {
                        self.closed_tabs
                            .push((u, self.manager.titulo(j), t.profile));
                        if self.closed_tabs.len() > 10 {
                            self.closed_tabs.remove(0);
                        }
                    }
                }
                self.manager.close(frame, j);
            }
            self.ultimo_rect = None;
        }
        if let Some(alvo) = close_right {
            let alvos: Vec<usize> = (alvo + 1..self.manager.len()).collect();
            for j in alvos.into_iter().rev() {
                if let Some(t) = self.manager.tabs().get(j) {
                    let u = self.manager.url_de(j);
                    if url::validate_navigation_url(&u) && !t.is_start {
                        self.closed_tabs
                            .push((u, self.manager.titulo(j), t.profile));
                        if self.closed_tabs.len() > 10 {
                            self.closed_tabs.remove(0);
                        }
                    }
                }
                self.manager.close(frame, j);
            }
            self.ultimo_rect = None;
        }
        if let Some(i) = fechar {
            if let Some(t) = self.manager.tabs().get(i) {
                let u = self.manager.url_de(i);
                if url::validate_navigation_url(&u) && !t.is_start {
                    self.closed_tabs
                        .push((u, self.manager.titulo(i), t.profile));
                    if self.closed_tabs.len() > 10 {
                        self.closed_tabs.remove(0);
                    }
                }
            }
            self.manager.close(frame, i);
            self.ultimo_rect = None;
        }
        if reabrir_fechada {
            if let Some((url, _, perfil)) = self.closed_tabs.pop() {
                let idx = self.manager.create(frame, perfil, Destino::Url(url));
                self.manager.activate(frame, idx);
                self.ultimo_rect = None;
            }
        }
        if duplicar_aba && !self.manager.is_empty() {
            let idx = self.manager.ativo();
            let u = self.manager.url_de(idx);
            if url::validate_navigation_url(&u) {
                let d2 = self.manager.create(
                    frame,
                    self.manager.active_profile(),
                    Destino::Url(u.clone()),
                );
                self.manager.activate(frame, d2);
                self.ultimo_rect = None;
            }
        }
        if abrir_tabs_mgr {
            self.show_tabs_mgr = !self.show_tabs_mgr;
            self.show_hist = false;
            self.show_fav = false;
            self.show_downloads = false;
            self.show_perms = false;
            self.show_settings = false;
        }
        if alternar_leitura && !self.manager.is_empty() {
            let idx = self.manager.ativo();
            if self.reader_tabs.contains(&idx) {
                self.reader_tabs.remove(&idx);
            } else {
                self.reader_tabs.insert(idx);
            }
            // Força repaint para aplicar o modo leitura na WebView via injeção CSS.
            let carregando = {
                let shared = self.manager.shared();
                let s = shared.lock().unwrap();
                s.nav
                    .get(&self.manager.tabs()[idx].id)
                    .map(|i| i.loading)
                    .unwrap_or(false)
            };
            if !carregando {
                if let Some(wv) = self.manager.wv_of(idx) {
                    let css = if self.reader_tabs.contains(&idx) {
                        "document.body.style.filter='grayscale(0.2)';document.body.style.fontFamily='serif';document.body.style.lineHeight='1.6';document.body.style.maxWidth='720px';document.body.style.margin='0 auto';document.body.style.padding='24px';"
                    } else {
                        "document.body.style.filter='';document.body.style.fontFamily='';document.body.style.lineHeight='';document.body.style.maxWidth='';document.body.style.margin='';document.body.style.padding='';"
                    };
                    let _ = wv.evaluate_script(&format!("(function(){{{} try{{document.body&&document.body.setAttribute('style',document.body.getAttribute('style')+';'+arguments[0]);}}catch{{}} }})();", css));
                }
            }
        }
        if ciclar_ant {
            if !self.manager.is_empty() {
                let n = self.manager.len() as i32;
                let alvo = ((self.manager.ativo() as i32 - 1).rem_euclid(n)) as usize;
                self.manager.activate(frame, alvo);
                self.ultimo_rect = None;
            }
        }
        if ciclar_prox {
            ciclar = Some(1);
        }
        if focar_hist {
            self.show_hist = true;
        }
        if focar_dl {
            self.show_downloads = true;
        }
        if fav_atual && !self.manager.is_empty() && !perfil_ativo.is_private() {
            let idx = self.manager.ativo();
            let u = self.manager.url_de(idx);
            if url::validate_navigation_url(&u) {
                toggle_fav = Some(u);
            }
        }
        if buscar_pagina {
            self.show_find = true;
            self.find_focus_pending = true;
        }
        if tela_cheia {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
        if devtools {
            log("devtools: não exposto pelo wry (use F12 do WebView2 se houver)");
        }
        if let Some(i) = ir_aba {
            if i < self.manager.len() {
                self.manager.activate(frame, i);
                self.ultimo_rect = None;
            }
        }
        if nova_normal {
            let idx = self.manager.create(frame, Profile::Normal, Destino::Start);
            self.manager.activate(frame, idx);
            self.ultimo_rect = None;
        }
        if nova_privada {
            let idx = self.manager.create(frame, Profile::Private, Destino::Start);
            self.manager.activate(frame, idx);
            self.ultimo_rect = None;
        }
        if let Some(alvo) = ir_para {
            if !self.manager.is_empty() {
                let idx = self.manager.ativo();
                self.manager.navegar(idx, &alvo);
            }
        }
        if let Some(url) = toggle_fav {
            if perfil_ativo.is_private() {
                log("favorito ignorado: aba privada não grava na sessão normal");
            } else {
                let titulo = {
                    let shared = self.manager.shared();
                    let s = shared.lock().unwrap();
                    s.nav
                        .get(&self.manager.tabs()[self.manager.ativo()].id)
                        .map(|i| i.title.clone())
                        .unwrap_or_default()
                };
                match self.store.toggle_bookmark_in(
                    Profile::Normal,
                    &url,
                    &titulo,
                    &self.fav_folder.clone(),
                ) {
                    Ok(_) => {}
                    Err(e) => log(&format!("favorito: {e}")),
                }
            }
        }

        self.manager.aplicar_layout(ctx, &mut self.ultimo_rect);

        let secs: u64 = std::env::var("BROWSER_QUIT_SECONDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if secs > 0 {
            if let Some(t) = self.criado_em {
                if t.elapsed().as_secs() >= secs {
                    for (i, tab) in self.manager.tabs().iter().enumerate() {
                        log(&format!(
                            "FINAL aba{i} id={} kind={} alive={} url={} titulo={}",
                            tab.id,
                            tab.profile as u8,
                            tab.alive(),
                            self.manager.url_de(i),
                            self.manager.titulo(i)
                        ));
                    }
                    for p in [Profile::Normal, Profile::Private] {
                        let (seen, blocked, avg) = self.stats.snapshot(p);
                        log(&format!("FINAL stats {p:?} vistos={seen} bloqueados={blocked} media_us={avg:.1}"));
                    }
                    match self.store.count_profile(Profile::Normal) {
                        Ok((h, b)) => log(&format!("FINAL db normal historico={h} favoritos={b}")),
                        Err(e) => log(&format!("FINAL db erro: {e}")),
                    }
                    log(&format!(
                        "auto-encerrando após {secs}s. mem_mb={:?} cpu_pct={:.1} pior_frame_ms={:.0}",
                        self.mem_mb, self.cpu_pct, self.pior_frame_ms
                    ));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        // Título da janela: mostra o título da aba ativa (ou só "Prism Browser").
        let t = if self.manager.is_empty() {
            "Prism Browser".to_string()
        } else {
            let ativo = self.manager.titulo(self.manager.ativo());
            let carregando = self.manager.tabs()[self.manager.ativo()].wv.is_some() && {
                let shared = self.manager.shared();
                let s = shared.lock().unwrap();
                s.nav
                    .get(&self.manager.tabs()[self.manager.ativo()].id)
                    .map(|i| i.loading)
                    .unwrap_or(false)
            };
            if carregando {
                format!("⏳ {} — Prism Browser", ativo)
            } else {
                format!("{} — Prism Browser", ativo)
            }
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(t));

        ctx.request_repaint_after(std::time::Duration::from_millis(400));
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1180.0, 800.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Prism Browser",
        options,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
}
