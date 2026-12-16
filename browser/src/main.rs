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

mod home;
mod metrics;
mod platform;
mod profile;
mod shields;
mod storage;
mod url;
mod webview_manager;
mod zoom;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui;

use metrics::{ProcessMetrics, working_set_mb};
use profile::Profile;
use shields::{InterceptStats, TestDomainFilter};
use storage::Store;
use webview_manager::{Destino, SharedState, WebViewManager};

pub fn log(msg: &str) {
    println!("[browser] {msg}");
    let _ = std::io::stdout().flush();
}

struct App {
    manager: WebViewManager,
    store: Arc<Store>,
    stats: Arc<InterceptStats>,
    addr: String,
    show_hist: bool,
    show_fav: bool,
    criado_em: Option<Instant>,
    ultimo_rect: Option<(i32, i32, u32, u32)>,
    ultimo_push_home: Option<Instant>,
    autotest_zoom_done: bool,
    autotabs_done: bool,
    iso_stage: u8,
    iso_priv_id: Option<String>,
    iso_logged: bool,
    maximize_stage: u8,
    metrics: ProcessMetrics,
    mem_mb: Option<f64>,
    cpu_pct: f64,
    ultima_medicao: Option<Instant>,
    focus_addr: bool,
}

impl App {
    fn new() -> Self {
        let store = match Store::open_default() {
            Ok(s) => {
                log("SQLite aberto");
                Arc::new(s)
            }
            Err(e) => {
                log(&format!("SQLite indisponível ({e}); usando banco em memória (sem persistência)"));
                Arc::new(Store::open_in_memory())
            }
        };
        let shared = Arc::new(Mutex::new(SharedState::default()));
        let stats = Arc::new(InterceptStats::new());
        let manager = WebViewManager::new(
            shared,
            store.clone(),
            Arc::new(TestDomainFilter),
            stats.clone(),
        );
        Self {
            manager,
            store,
            stats,
            addr: String::new(),
            show_hist: false,
            show_fav: false,
            criado_em: None,
            ultimo_rect: None,
            ultimo_push_home: None,
            autotest_zoom_done: false,
            autotabs_done: false,
            iso_stage: 0,
            iso_priv_id: None,
            iso_logged: false,
            maximize_stage: 0,
            metrics: ProcessMetrics::new(),
            mem_mb: None,
            cpu_pct: 0.0,
            ultima_medicao: None,
            focus_addr: false,
        }
    }

    fn aba_finalizada(&self, id: &str) -> bool {
        let s = self.manager.shared();
        let s = s.lock().unwrap();
        s.nav.get(id).map(|i| !i.loading && url::validate_navigation_url(&i.url)).unwrap_or(false)
    }

    fn id_da_aba(&self, idx: usize) -> Option<String> {
        self.manager.tabs().get(idx).map(|t| t.id.clone())
    }

    /// Autoteste de isolamento (BROWSER_AUTOTEST_ISOLATION=1):
    /// planta um marcador no perfil normal, cria a aba privada, lê de lá
    /// via callback e loga o veredito. Encerra a janela ao concluir.
    fn passo_isolamento(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if std::env::var("BROWSER_AUTOTEST_ISOLATION").is_err() {
            return;
        }
        match self.iso_stage {
            0 => {
                if let Some(id0) = self.id_da_aba(0) {
                    if self.aba_finalizada(&id0) {
                        if let Some(wv) = self.manager.wv_of(0) {
                            let _ = wv.evaluate_script("localStorage.setItem('marcador','normal-plantado');");
                        }
                        log("ISOLATION marcador plantado na aba normal");
                        self.iso_stage = 1;
                    }
                }
            }
            1 => {
                let idx = self.manager.create(frame, Profile::Private, Destino::Url("https://example.com".into()));
                self.manager.activate(frame, idx);
                self.iso_priv_id = self.id_da_aba(idx);
                self.iso_stage = 2;
                log("ISOLATION aba privada criada; aguardando carregar");
            }
            2 => {
                let Some(pid) = self.iso_priv_id.clone() else { return };
                if self.aba_finalizada(&pid) {
                    if let Some(idx) = self.manager.tabs().iter().position(|t| t.id == pid) {
                        let shared_cb = self.manager.shared();
                        if let Some(wv) = self.manager.wv_of(idx) {
                            let _ = wv.evaluate_script_with_callback(
                                "localStorage.getItem('marcador')",
                                move |res| {
                                    if let Ok(mut s) = shared_cb.lock() {
                                        s.iso_result = Some(res);
                                    }
                                },
                            );
                        }
                    }
                    self.iso_stage = 3;
                }
            }
            3 => {
                if self.iso_logged {
                    return;
                }
                let res = {
                    let shared = self.manager.shared();
                    let v = shared.lock().unwrap().iso_result.clone();
                    v
                };
                if let Some(res) = res {
                    let passou = res == "null";
                    log(&format!("ISOLATION_RESULT marcador_privada={res} PASS={passou}"));
                    self.iso_logged = true;
                    self.iso_stage = 4;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            _ => {}
        }
    }

    fn passo_autotabs(&mut self, frame: &mut eframe::Frame) {
        if self.autotabs_done {
            return;
        }
        let Ok(v) = std::env::var("BROWSER_AUTOTEST_TABS") else { return };
        let Ok(n) = v.parse::<usize>() else { return };
        let n = n.clamp(2, 12);
        if self.manager.len() < 1 {
            return;
        }
        while self.manager.len() < n {
            self.manager.create(frame, Profile::Normal, Destino::Url("https://example.com".into()));
        }
        self.manager.activate(frame, 0);
        log(&format!(
            "AUTOTABS total={} vivas={} (limite do manager)",
            self.manager.len(),
            self.manager.alive_count()
        ));
        // Exercita a restauração: ativa uma aba suspensa (recria a WebView) e volta.
        let suspensa = self.manager.tabs().iter().position(|t| !t.alive());
        if let Some(i) = suspensa {
            self.manager.activate(frame, i);
            log(&format!("AUTOTABS restaurada idx={i} vivas={}", self.manager.alive_count()));
            self.manager.activate(frame, 0);
        }
        self.autotabs_done = true;
    }

    fn passo_maximizar(&mut self, ctx: &egui::Context) {
        if std::env::var("BROWSER_AUTOTEST_MAXIMIZE").is_err() {
            return;
        }
        let Some(t0) = self.criado_em else { return };
        let el = t0.elapsed().as_secs();
        if self.maximize_stage == 0 && el >= 3 {
            log("AUTOTEST maximizando janela");
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            self.maximize_stage = 1;
        } else if self.maximize_stage == 1 && el >= 9 {
            log("AUTOTEST restaurando janela");
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            self.maximize_stage = 2;
        }
    }

    fn medir(&mut self) {
        let agora = Instant::now();
        let deve = self.ultima_medicao.map(|t| t.elapsed() >= std::time::Duration::from_secs(2)).unwrap_or(true);
        if deve {
            self.mem_mb = working_set_mb();
            self.cpu_pct = self.metrics.cpu_percent();
            self.ultima_medicao = Some(agora);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.manager.is_empty() {
            self.criado_em = Some(Instant::now());
            let isolamento = std::env::var("BROWSER_AUTOTEST_ISOLATION").is_ok();
            let destino = if isolamento {
                Destino::Url("https://example.com".into())
            } else {
                match std::env::var("BROWSER_AUTOTEST_URL") {
                    Ok(u) if !u.trim().is_empty() => {
                        log(&format!("autoteste: primeira aba -> {u}"));
                        Destino::Url(u)
                    }
                    _ => Destino::Start,
                }
            };
            let idx = self.manager.create(frame, Profile::Normal, destino);
            self.manager.activate(frame, idx);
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
        self.passo_isolamento(ctx, frame);
        self.passo_maximizar(ctx);
        self.manager.processar_pendentes();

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

        // Atalhos: zoom (imediato) + ações com frame (adiadas via flags).
        let (ctrl, mais, menos, zero, tecla_t, tecla_w, tecla_tab, tecla_l) = ctx.input(|i| {
            (
                i.modifiers.ctrl,
                i.key_pressed(egui::Key::Equals) || i.key_pressed(egui::Key::Plus),
                i.key_pressed(egui::Key::Minus),
                i.key_pressed(egui::Key::Num0),
                i.key_pressed(egui::Key::T),
                i.key_pressed(egui::Key::W),
                i.key_pressed(egui::Key::Tab),
                i.key_pressed(egui::Key::L),
            )
        });
        let mut fechar: Option<usize> = None;
        let mut zoom_cmd: Option<i32> = None;
        let mut zoom_reset = false;
        let mut nova_normal = ctrl && tecla_t;
        let mut nova_privada = false;
        let mut ir_para: Option<String> = None;
        let mut toggle_fav: Option<String> = None;
        let mut ciclar: Option<i32> = None;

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
            } else if tecla_l {
                self.focus_addr = true;
            }
        }

        let perfil_ativo = self.manager.active_profile();
        let titulos: Vec<String> = (0..self.manager.len()).map(|i| self.manager.titulo(i)).collect();

        egui::TopBottomPanel::top("chrome").show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (i, titulo) in titulos.iter().enumerate() {
                    let privado = self.manager.tabs()[i].profile.is_private();
                    let suspensa = !self.manager.tabs()[i].alive();
                    let mut rotulo = if privado { format!("🕶 {titulo}") } else { titulo.clone() };
                    if suspensa {
                        rotulo.push_str(" (suspensa)");
                    }
                    if ui.selectable_label(i == self.manager.ativo(), rotulo).clicked() {
                        ciclar = Some(i as i32 - self.manager.ativo() as i32);
                    }
                    if ui.button("×").clicked() {
                        fechar = Some(i);
                    }
                }
                if ui.button("+").clicked() {
                    nova_normal = true;
                }
                if ui.button("🕶 privada").clicked() {
                    nova_privada = true;
                }
            });
            ui.horizontal(|ui| {
                if !self.manager.is_empty() {
                    let idx = self.manager.ativo();
                    if ui.button("◀").clicked() {
                        if let Some(wv) = self.manager.wv_of(idx) { let _ = wv.go_back(); }
                    }
                    if ui.button("▶").clicked() {
                        if let Some(wv) = self.manager.wv_of(idx) { let _ = wv.go_forward(); }
                    }
                    if ui.button("⟳").clicked() {
                        if let Some(wv) = self.manager.wv_of(idx) { let _ = wv.reload(); }
                    }
                    ui.separator();
                    if ui.button("－").on_hover_text("Diminuir zoom (Ctrl+-)").clicked() {
                        zoom_cmd = Some(-1);
                    }
                    let pct = format!("{:.0}%", self.manager.tabs()[idx].zoom * 100.0);
                    if ui.button(&pct).on_hover_text("Redefinir zoom (Ctrl+0)").clicked() {
                        zoom_reset = true;
                    }
                    if ui.button("＋").on_hover_text("Aumentar zoom (Ctrl++)").clicked() {
                        zoom_cmd = Some(1);
                    }
                    ui.separator();
                }
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.addr)
                        .hint_text("Buscar no Google ou digitar endereço")
                        .desired_width(f32::INFINITY),
                );
                if self.focus_addr {
                    resp.request_focus();
                    self.focus_addr = false;
                }
                let editing = resp.has_focus();
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ir_para = Some(self.addr.clone());
                }
                if ui.button("Ir").clicked() {
                    ir_para = Some(self.addr.clone());
                }
                let url = self.manager.url_atual();
                if perfil_ativo.is_private() {
                    // Favorito de aba privada NUNCA toca a sessão normal.
                    ui.add_enabled(false, egui::Button::new("☆"))
                        .on_hover_text("Favoritos indisponíveis em aba privada");
                } else {
                    let eh_fav = self.store.is_bookmarked(Profile::Normal, &url);
                    if ui.button(if eh_fav { "★" } else { "☆" }).on_hover_text("Favoritar").clicked() {
                        if url::validate_navigation_url(&url) {
                            toggle_fav = Some(url.clone());
                        }
                    }
                }
                if ui.checkbox(&mut self.show_hist, "Histórico").clicked() {}
                if ui.checkbox(&mut self.show_fav, "Favoritos").clicked() {}
                if !editing && !url.is_empty() {
                    self.addr = url;
                }
            });
        });

        if self.show_hist {
            egui::SidePanel::left("hist").resizable(true).default_width(300.0).show(ctx, |ui| {
                ui.heading("Histórico");
                if perfil_ativo.is_private() {
                    ui.label("Aba privada: nada é salvo (histórico do perfil fica na sessão normal).");
                }
                let hist = self.store.history(perfil_ativo, 200).unwrap_or_default();
                for e in &hist {
                    let rotulo = if e.title.is_empty() { e.url.clone() } else { e.title.clone() };
                    if ui.button(format!("{rotulo}\n{}", e.url)).clicked() {
                        ir_para = Some(e.url.clone());
                    }
                }
                if ui.add_enabled(!perfil_ativo.is_private(), egui::Button::new("Limpar histórico")).clicked() {
                    if let Err(e) = self.store.clear_history(perfil_ativo) {
                        log(&format!("limpar histórico: {e}"));
                    }
                }
            });
        }
        if self.show_fav {
            egui::SidePanel::right("fav").resizable(true).default_width(300.0).show(ctx, |ui| {
                ui.heading("Favoritos");
                if perfil_ativo.is_private() {
                    ui.label("Aba privada: favoritos normais não são acessados aqui.");
                }
                let favs = self.store.bookmarks(perfil_ativo).unwrap_or_default();
                for e in &favs {
                    let rotulo = if e.title.is_empty() { e.url.clone() } else { e.title.clone() };
                    if ui.button(format!("{rotulo}\n{}", e.url)).clicked() {
                        ir_para = Some(e.url.clone());
                    }
                }
            });
        }

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            let (seen, blocked, avg_us) = self.stats.snapshot(perfil_ativo);
            let carregando = {
                if self.manager.is_empty() {
                    false
                } else {
                    let id = self.manager.tabs()[self.manager.ativo()].id.clone();
                    let shared = self.manager.shared();
                    let s = shared.lock().unwrap();
                    s.nav.get(&id).map(|i| i.loading).unwrap_or(false)
                }
            };
            let mem_txt = self.mem_mb.map(|m| format!("{m:.0} MB")).unwrap_or_else(|| "? MB".into());
            ui.label(format!(
                "{}  •  {}  •  vistos={seen} bloqueados={blocked} ({avg_us:.0}µs/req)  •  mem {mem_txt} cpu {:.0}%  •  {}",
                if carregando { "carregando…" } else { "pronto" },
                if perfil_ativo.is_private() { "privada" } else { "normal" },
                self.cpu_pct,
                self.manager.url_atual()
            ));
        });

        if let Some(dir) = zoom_cmd {
            if !self.manager.is_empty() {
                let idx = self.manager.ativo();
                self.manager.zoom_passos(idx, dir);
            }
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
        if let Some(i) = fechar {
            self.manager.close(frame, i);
            self.ultimo_rect = None;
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
                    s.nav.get(&self.manager.tabs()[self.manager.ativo()].id)
                        .map(|i| i.title.clone())
                        .unwrap_or_default()
                };
                match self.store.toggle_bookmark(Profile::Normal, &url, &titulo) {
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
                        "auto-encerrando após {secs}s. mem_mb={:?} cpu_pct={:.1}",
                        self.mem_mb, self.cpu_pct
                    ));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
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
