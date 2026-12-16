//! Autotests dirigidos por variáveis de ambiente (isolamento, download,
//! abas em massa, maximizar). Só rodam quando as envs estão definidas.

use eframe::egui;

use crate::log;
use crate::profile::Profile;
use crate::url;
use crate::webview_manager::Destino;

use super::App;

impl App {
    fn aba_finalizada(&self, id: &str) -> bool {
        let s = self.manager.shared();
        let s = s.lock().unwrap();
        s.nav
            .get(id)
            .map(|i| !i.loading && url::validate_navigation_url(&i.url))
            .unwrap_or(false)
    }

    fn id_da_aba(&self, idx: usize) -> Option<String> {
        self.manager.tabs().get(idx).map(|t| t.id.clone())
    }

    /// Autoteste de isolamento (BROWSER_AUTOTEST_ISOLATION=1):
    /// planta um marcador no perfil normal, cria a aba privada, lê de lá
    /// via callback e loga o veredito. Encerra a janela ao concluir.
    pub(super) fn passo_isolamento(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if std::env::var("BROWSER_AUTOTEST_ISOLATION").is_err() {
            return;
        }
        match self.iso_stage {
            0 => {
                if let Some(id0) = self.id_da_aba(0) {
                    if self.aba_finalizada(&id0) {
                        if let Some(wv) = self.manager.wv_of(0) {
                            let _ = wv.evaluate_script(
                                "localStorage.setItem('marcador','normal-plantado'); document.cookie='iso_marcador=normal';",
                            );
                        }
                        log("ISOLATION marcador plantado na aba normal");
                        self.iso_stage = 1;
                    }
                }
            }
            1 => {
                let idx = self.manager.create(
                    frame,
                    Profile::Private,
                    Destino::Url("https://example.com".into()),
                );
                self.manager.activate(frame, idx);
                self.iso_priv_id = self.id_da_aba(idx);
                self.iso_stage = 2;
                log("ISOLATION aba privada criada; aguardando carregar");
            }
            2 => {
                let Some(pid) = self.iso_priv_id.clone() else {
                    return;
                };
                if self.aba_finalizada(&pid) {
                    if let Some(idx) = self.manager.tabs().iter().position(|t| t.id == pid) {
                        let shared_cb = self.manager.shared();
                        if let Some(wv) = self.manager.wv_of(idx) {
                            let _ = wv.evaluate_script_with_callback(
                                "JSON.stringify({ls: localStorage.getItem('marcador'), cookie: document.cookie})",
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
                    // O callback devolve o valor JS serializado (aspas escapadas).
                    let limpo = res.replace('\\', "");
                    let ls_null = limpo.contains("\"ls\":null");
                    let vazou_cookie = limpo.contains("iso_marcador=normal");
                    let passou = ls_null && !vazou_cookie;
                    let cookies_priv = self
                        .iso_priv_id
                        .as_deref()
                        .and_then(|pid| self.manager.tabs().iter().position(|t| t.id == pid))
                        .and_then(|i| self.manager.wv_of(i))
                        .and_then(|wv| wv.cookies_for_url("https://example.com").ok())
                        .map(|v| v.len());
                    log(&format!(
                        "ISOLATION_RESULT ls_null={ls_null} vazou_cookie={vazou_cookie} cookies_privada={cookies_priv:?} raw={res} PASS={passou}"
                    ));
                    self.iso_logged = true;
                    self.iso_stage = 4;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            _ => {}
        }
    }

    /// Autoteste de download (BROWSER_AUTOTEST_DOWNLOAD=1): clica num link
    /// de download real a partir da página já carregada e deixa os handlers
    /// do manager salvarem + registrarem.
    pub(super) fn passo_autodownload(&mut self) {
        if self.autodl_done || std::env::var("BROWSER_AUTOTEST_DOWNLOAD").is_err() {
            return;
        }
        let Some(id0) = self.id_da_aba(0) else { return };
        if !self.aba_finalizada(&id0) {
            return;
        }
        if let Some(wv) = self.manager.wv_of(0) {
            let alvo = std::env::var("BROWSER_AUTOTEST_DOWNLOAD_URL")
                .ok()
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| {
                    "https://www.google.com/images/branding/googlelogo/1x/googlelogo_color_272x92dp.png".to_string()
                });
            let js = format!(
                "const a=document.createElement('a'); a.href='{}'; a.download='prism-dl-test.png'; document.body.appendChild(a); a.click();",
                alvo.replace('\'', "%27")
            );
            let _ = wv.evaluate_script(&js);
            log("AUTOTEST_DOWNLOAD disparo feito");
        }
        self.autodl_done = true;
    }

    pub(super) fn passo_autotabs(&mut self, frame: &mut eframe::Frame) {
        if self.autotabs_done {
            return;
        }
        let Ok(v) = std::env::var("BROWSER_AUTOTEST_TABS") else {
            return;
        };
        let Ok(n) = v.parse::<usize>() else { return };
        let n = n.clamp(2, 12);
        if self.manager.len() < 1 {
            return;
        }
        while self.manager.len() < n {
            self.manager.create(
                frame,
                Profile::Normal,
                Destino::Url("https://example.com".into()),
            );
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
            log(&format!(
                "AUTOTABS restaurada idx={i} vivas={}",
                self.manager.alive_count()
            ));
            self.manager.activate(frame, 0);
        }
        self.autotabs_done = true;
    }

    pub(super) fn passo_maximizar(&mut self, ctx: &egui::Context) {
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
}
