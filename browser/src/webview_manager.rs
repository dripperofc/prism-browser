//! WebViewManager: dono do ciclo de vida das abas/WebViews.
//!
//! Responsabilidades:
//! - criar e destruir WebViews (normal e privada — ambientes nunca compartilhados);
//! - ativar/restaurar abas (recriando a WebView se estiver suspensa);
//! - suspender abas inativas por LRU quando o número de WebViews vivas passa de
//!   `MAX_ALIVE_TABS` (a aba ativa nunca é suspensa);
//! - aplicar layout (bounds físicos) respeitando o `pixels_per_point` atual;
//! - processar a ponte IPC com validação de origem/formato;
//! - empurrar dados para a home respeitando o perfil de cada aba.
//!
//! A casca (egui) não toca em `WebView` diretamente: só pede operações ao manager.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2Environment};
use wry::{
    NewWindowResponse, PageLoadEvent, PermissionResponse, Rect, WebView, WebViewBuilder,
    WebViewExtWindows,
};

use crate::home::START_HTML;
use crate::log;
use crate::profile::Profile;
use crate::shields::{InterceptStats, RequestFilter};
use crate::storage::Store;
use crate::url::{normalize_input, parse_ipc_nav, validate_navigation_url};
use crate::zoom;

pub const MAX_ALIVE_TABS: usize = 6;

#[derive(Clone, Default)]
pub struct NavInfo {
    pub url: String,
    pub title: String,
    pub loading: bool,
}

/// Estado trocado com os handlers das WebViews (thread principal do WebView2
/// chama os handlers; a casca lê/atualiza sob o mesmo mutex).
#[derive(Default)]
pub struct SharedState {
    pub nav: HashMap<String, NavInfo>,
    /// (tab_id, mensagem) vindas da ponte JS→Rust. `nav:` só vale da home;
    /// `win:` (window.open roteado) vale de qualquer aba, mas só com URL http(s).
    pub pending: Vec<(String, String)>,
    /// Resultado do autoteste de isolamento (BROWSER_AUTOTEST_ISOLATION).
    pub iso_result: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Destino {
    Start,
    Url(String),
}

pub struct Tab {
    pub id: String,
    pub wv: Option<WebView>,
    pub profile: Profile,
    pub is_start: bool,
    pub zoom: f64,
    ultimo_uso: u64,
}

impl Tab {
    pub fn alive(&self) -> bool {
        self.wv.is_some()
    }
}

/// Retângulo físico (x, y, w, h) a partir do retângulo lógico do egui.
/// Função pura para ser testável nos fatores de escala comuns (100/125/150/200%).
pub fn compute_bounds(min_x: f32, min_y: f32, largura: f32, altura: f32, sf: f32) -> (i32, i32, u32, u32) {
    let sf = if sf > 0.0 { sf } else { 1.0 };
    (
        (min_x * sf).round() as i32,
        (min_y * sf).round() as i32,
        (largura * sf).max(1.0) as u32,
        (altura * sf).max(1.0) as u32,
    )
}

pub struct WebViewManager {
    tabs: Vec<Tab>,
    ativo: usize,
    seq: u64,
    max_alive: usize,
    shared: Arc<Mutex<SharedState>>,
    store: Arc<Store>,
    filter: Arc<dyn RequestFilter>,
    stats: Arc<InterceptStats>,
}

impl WebViewManager {
    pub fn new(
        shared: Arc<Mutex<SharedState>>,
        store: Arc<Store>,
        filter: Arc<dyn RequestFilter>,
        stats: Arc<InterceptStats>,
    ) -> Self {
        Self {
            tabs: Vec::new(),
            ativo: 0,
            seq: 0,
            max_alive: MAX_ALIVE_TABS,
            shared,
            store,
            filter,
            stats,
        }
    }

    pub fn shared(&self) -> Arc<Mutex<SharedState>> {
        self.shared.clone()
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn ativo(&self) -> usize {
        self.ativo
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_profile(&self) -> Profile {
        if self.tabs.is_empty() {
            Profile::Normal
        } else {
            self.tabs[self.ativo].profile
        }
    }

    pub fn alive_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.alive()).count()
    }

    pub fn wv_of(&self, idx: usize) -> Option<&WebView> {
        self.tabs.get(idx).and_then(|t| t.wv.as_ref())
    }

    fn touch(&mut self, idx: usize) {
        self.seq += 1;
        self.tabs[idx].ultimo_uso = self.seq;
    }

    pub fn create(&mut self, frame: &mut eframe::Frame, profile: Profile, destino: Destino) -> usize {
        let prefixo = if profile.is_private() { "p" } else { "t" };
        self.seq += 1;
        let id = format!("{prefixo}{}", self.seq);
        let is_start = matches!(destino, Destino::Start);
        let wv = self.build_webview(frame, &id, profile, destino);
        self.tabs.push(Tab { id, wv: Some(wv), profile, is_start, zoom: 1.0, ultimo_uso: self.seq });
        let idx = self.tabs.len() - 1;
        log(&format!("aba criada idx={idx} perfil={profile:?} start={is_start}"));
        idx
    }

    fn destino_restauracao(&self, idx: usize) -> Destino {
        let tab = &self.tabs[idx];
        if tab.is_start {
            return Destino::Start;
        }
        let s = self.shared.lock().unwrap();
        if let Some(info) = s.nav.get(&tab.id) {
            if validate_navigation_url(&info.url) {
                return Destino::Url(info.url.clone());
            }
        }
        Destino::Start
    }

    /// Garante que a aba esteja ativa e viva (recria a WebView se suspensa,
    /// reaplicando o zoom anterior), depois aplica o limite de abas vivas.
    pub fn activate(&mut self, frame: &mut eframe::Frame, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.tabs[idx].wv.is_none() {
            let destino = self.destino_restauracao(idx);
            let id = self.tabs[idx].id.clone();
            let profile = self.tabs[idx].profile;
            let zoom_salvo = self.tabs[idx].zoom;
            let wv = self.build_webview(frame, &id, profile, destino);
            if zoom_salvo != 1.0 {
                let _ = wv.zoom(zoom_salvo);
            }
            self.tabs[idx].wv = Some(wv);
            log(&format!("aba {id} restaurada (estava suspensa) zoom={zoom_salvo:.2}"));
        }
        self.ativo = idx;
        self.touch(idx);
        self.enforce_limit();
    }

    pub fn suspend(&mut self, idx: usize) {
        if idx < self.tabs.len() && self.tabs[idx].wv.is_some() {
            let id = self.tabs[idx].id.clone();
            self.tabs[idx].wv = None;
            log(&format!("aba {id} suspensa (WebView destruída; estado preservado)"));
        }
    }

    fn enforce_limit(&mut self) {
        while self.alive_count() > self.max_alive {
            let vítima = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(i, t)| *i != self.ativo && t.alive())
                .min_by_key(|(_, t)| t.ultimo_uso)
                .map(|(i, _)| i);
            match vítima {
                Some(i) => self.suspend(i),
                None => break,
            }
        }
    }

    pub fn close(&mut self, frame: &mut eframe::Frame, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let t = self.tabs.remove(idx);
        log(&format!("fechando aba {} ({:?})", t.id, t.profile));
        drop(t);
        if self.tabs.is_empty() {
            self.ativo = 0;
            return;
        }
        if idx < self.ativo {
            self.ativo -= 1;
        } else if self.ativo >= self.tabs.len() {
            self.ativo = self.tabs.len() - 1;
        }
        let alvo = self.ativo;
        self.activate(frame, alvo);
    }

    pub fn navegar(&mut self, idx: usize, entrada: &str) -> bool {
        let url = normalize_input(entrada);
        if !validate_navigation_url(&url) {
            log(&format!("navegação rejeitada (URL inválida/esquema não permitido): {entrada:?}"));
            return false;
        }
        if idx >= self.tabs.len() {
            return false;
        }
        self.tabs[idx].is_start = false;
        match &self.tabs[idx].wv {
            Some(wv) => {
                log(&format!("navegar [{}]: {url}", self.tabs[idx].id));
                match wv.load_url(&url) {
                    Ok(()) => true,
                    Err(e) => {
                        log(&format!("load_url falhou: {e:?}"));
                        false
                    }
                }
            }
            None => {
                log(&format!("navegar: aba {} suspensa (ative-a antes)", self.tabs[idx].id));
                false
            }
        }
    }

    pub fn aplicar_zoom(&mut self, idx: usize, valor: f64) {
        let valor = zoom::clamp_level(valor);
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs[idx].zoom = valor;
        if let Some(wv) = &self.tabs[idx].wv {
            match wv.zoom(valor) {
                Ok(()) => log(&format!("zoom [{}] = {:.0}%", self.tabs[idx].id, valor * 100.0)),
                Err(e) => log(&format!("zoom falhou: {e:?}")),
            }
        }
    }

    pub fn zoom_passos(&mut self, idx: usize, dir: i32) {
        if idx >= self.tabs.len() {
            return;
        }
        let atual = self.tabs[idx].zoom;
        let alvo = if dir > 0 { zoom::next_level(atual) } else { zoom::prev_level(atual) };
        if let Some(n) = alvo {
            self.aplicar_zoom(idx, n);
        }
    }

    pub fn aplicar_layout(&mut self, ctx: &eframe::egui::Context, ultimo: &mut Option<(i32, i32, u32, u32)>) {
        let rect = ctx.available_rect();
        let sf = ctx.pixels_per_point();
        let atual = compute_bounds(rect.min.x, rect.min.y, rect.width(), rect.height(), sf);
        if *ultimo == Some(atual) {
            return;
        }
        *ultimo = Some(atual);
        let (x, y, w, h) = atual;
        for (i, t) in self.tabs.iter().enumerate() {
            if let Some(wv) = &t.wv {
                if i == self.ativo {
                    let _ = wv.set_visible(true);
                    let _ = wv.set_bounds(Rect {
                        position: winit::dpi::Position::Physical(winit::dpi::PhysicalPosition { x, y }),
                        size: winit::dpi::Size::Physical(winit::dpi::PhysicalSize { width: w, height: h }),
                    });
                } else {
                    let _ = wv.set_visible(false);
                }
            }
        }
    }

    pub fn titulo(&self, idx: usize) -> String {
        let tab = &self.tabs[idx];
        let s = self.shared.lock().unwrap();
        if let Some(info) = s.nav.get(&tab.id) {
            if !info.title.is_empty() {
                return info.title.clone();
            }
            if !info.url.is_empty() {
                return info.url.clone();
            }
        }
        match tab.profile {
            Profile::Private => "Nova aba privada".to_string(),
            Profile::Normal => "Nova aba".to_string(),
        }
    }

    pub fn url_de(&self, idx: usize) -> String {
        if idx >= self.tabs.len() {
            return String::new();
        }
        let id = self.tabs[idx].id.clone();
        let s = self.shared.lock().unwrap();
        s.nav.get(&id).map(|i| i.url.clone()).unwrap_or_default()
    }

    pub fn url_atual(&self) -> String {
        self.url_de(self.ativo)
    }

    /// Processa a fila IPC com validação de origem:
    /// - `nav:` só é aceito de abas de início (home) ainda não navegadas;
    /// - `win:` (window.open roteado) só com URL http(s) válida;
    /// - todo o resto é rejeitado e logado.
    pub fn processar_pendentes(&mut self) {
        let pendentes: Vec<(String, String)> = {
            let mut s = self.shared.lock().unwrap();
            std::mem::take(&mut s.pending)
        };
        for (tab_id, msg) in pendentes {
            let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
                log(&format!("IPC ignorado: aba desconhecida {tab_id}"));
                continue;
            };
            if let Some(rest) = msg.strip_prefix("win:") {
                let rest = rest.trim();
                if validate_navigation_url(rest) {
                    self.navegar(idx, rest);
                } else {
                    log(&format!("IPC win: rejeitado (URL inválida) de {tab_id}"));
                }
            } else if msg.starts_with("nav:") {
                let em_home = {
                    let url_nav = self.url_de(idx);
                    self.tabs[idx].is_start && (url_nav.is_empty() || url_nav == "about:blank")
                };
                if !em_home {
                    log(&format!("IPC nav: rejeitado (origem não é a home) de {tab_id}"));
                    continue;
                }
                match parse_ipc_nav(&msg) {
                    Some(url) => {
                        self.navegar(idx, &url);
                    }
                    None => log(&format!("IPC nav: rejeitado (formato/URL inválida) de {tab_id}")),
                }
            } else {
                log(&format!("IPC rejeitado (mensagem não reconhecida) de {tab_id}: {:.40}", msg));
            }
        }
    }

    /// Injeta stats/recentes nas homes **vivas**, respeitando o perfil de cada aba.
    pub fn empurrar_home_data(&self) {
        for tab in &self.tabs {
            if !tab.is_start {
                continue;
            }
            let Some(wv) = &tab.wv else { continue };
            let recentes = self.store.history(tab.profile, 6).unwrap_or_default();
            let dados = crate::home::home_data(tab.profile, &self.stats, &recentes);
            let js = format!("window.__homeData && window.__homeData({dados});");
            let _ = wv.evaluate_script(&js);
        }
    }

    fn build_webview(
        &self,
        frame: &mut eframe::Frame,
        id: &str,
        profile: Profile,
        destino: Destino,
    ) -> WebView {
        let shared_ipc = self.shared.clone();
        let shared_title = self.shared.clone();
        let shared_load = self.shared.clone();
        let shared_nw = self.shared.clone();
        let store = self.store.clone();
        let id_ipc = id.to_string();
        let id_load = id.to_string();
        let id_title = id.to_string();
        let id_nw = id.to_string();

        let mut b = WebViewBuilder::new()
            .with_id(Box::leak(id.to_string().into_boxed_str()) as &str)
            .with_ipc_handler(move |req: http::Request<String>| {
                let corpo = req.body().clone();
                if let Ok(mut s) = shared_ipc.lock() {
                    // Limite defensivo da fila: nada de páginas inundando a casca.
                    if s.pending.len() < 64 {
                        s.pending.push((id_ipc.clone(), corpo));
                    }
                }
            })
            .with_document_title_changed_handler(move |title: String| {
                if let Ok(mut s) = shared_title.lock() {
                    s.nav.entry(id_title.clone()).or_default().title = title;
                }
            })
            .with_on_page_load_handler(move |ev, url| {
                let finished = matches!(ev, PageLoadEvent::Finished);
                let para_gravar: Option<(String, String)> = {
                    let mut s = shared_load.lock().unwrap();
                    let info = s.nav.entry(id_load.clone()).or_default();
                    info.url = url.clone();
                    info.loading = !finished;
                    if finished && validate_navigation_url(&url) {
                        Some((url.clone(), info.title.clone()))
                    } else {
                        None
                    }
                };
                if let Some((u, t)) = para_gravar {
                    // A Store também se recusa a gravar para perfil privado.
                    if let Err(e) = store.record_history(profile, &u, &t) {
                        log(&format!("histórico: {e}"));
                    }
                }
                let nome_ev = if finished { "Finished" } else { "Started" };
                log(&format!("[load:{id_load}] {nome_ev} {url}"));
            })
            // Permissões (câmera/microfone/localização/notificações): negadas por padrão.
            .with_permission_handler(|kind| {
                log(&format!("permissão negada por padrão: {kind:?}"));
                PermissionResponse::Deny
            })
            // window.open: nunca abre janela/chrome nova; volta como navegação validada.
            .with_new_window_req_handler(move |url, _features| {
                if let Ok(mut s) = shared_nw.lock() {
                    s.pending.push((id_nw.clone(), format!("win:{url}")));
                }
                NewWindowResponse::Deny
            });

        b = match destino {
            Destino::Start => b.with_html(START_HTML),
            Destino::Url(u) => b.with_url(u),
        };
        if profile.is_private() {
            b = b.with_incognito(true);
        }

        let wv = b.build_as_child(&*frame).expect("criar webview");
        let core: ICoreWebView2 = wv.webview();
        let env: ICoreWebView2Environment = wv.environment();
        crate::platform::register_interception(&core, &env, profile, self.filter.clone(), self.stats.clone());
        wv
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_nos_fatores_comuns() {
        // 1100x700 lógicos a partir de (0, 22)
        assert_eq!(compute_bounds(0.0, 22.0, 1100.0, 700.0, 1.0), (0, 22, 1100, 700));
        assert_eq!(compute_bounds(0.0, 22.0, 1100.0, 700.0, 1.25), (0, 28, 1375, 875));
        assert_eq!(compute_bounds(0.0, 22.0, 1100.0, 700.0, 1.5), (0, 33, 1650, 1050));
        assert_eq!(compute_bounds(0.0, 22.0, 1100.0, 700.0, 2.0), (0, 44, 2200, 1400));
        assert_eq!(compute_bounds(0.0, 0.0, 0.0, 0.0, 0.0), (0, 0, 1, 1));
    }
}
