// Spike Fase 0 (descartável): prova composição eframe/egui x WebView2 (child),
// 2 abas + 1 privada (incognito), interceptação NATIVA via COM bloqueando um
// domínio de teste, init script antes da página, e isolamento de localStorage
// entre perfil normal e privado. Sem valor de produto — só evidência.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Environment, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
};
use webview2_com::WebResourceRequestedEventHandler;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::System::Com::{CoTaskMemFree, IStream};
use windows::Win32::UI::Shell::SHCreateMemStream;
use wry::{PageLoadEvent, Rect, WebView, WebViewBuilder, WebViewExtWindows};

static BLOQUEADOS: AtomicUsize = AtomicUsize::new(0);
static VISTOS: AtomicUsize = AtomicUsize::new(0);
static TEMPO_TOTAL_NS: AtomicU64 = AtomicU64::new(0);

fn log(msg: &str) {
    println!("[fase0] {msg}");
    let _ = std::io::stdout().flush();
}

const DOMINIOS_BLOQUEADOS: [&str; 2] = ["blocked.invalid", "tracker.fase0.test"];

fn deve_bloquear(uri: &str) -> bool {
    DOMINIOS_BLOQUEADOS.iter().any(|d| uri.contains(d))
}

fn resposta_dummy(
    env: &ICoreWebView2Environment,
) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceResponse> {
    let stream: IStream = unsafe { SHCreateMemStream(Some(&[]))? };
    let ok = HSTRING::from("OK");
    let headers = HSTRING::from("Content-Type: text/plain\r\n");
    unsafe { env.CreateWebResourceResponse(&stream, 200, &ok, &headers).ok() }
}

/// Registra o handler nativo de interceptação no ICoreWebView2 da webview.
/// Este é o caminho (a) do plano: WebViewExtWindows expõe o objeto COM.
fn registrar_interceptacao(webview: &ICoreWebView2, env: &ICoreWebView2Environment, rotulo: &str) {
    let env2 = env.clone();
    let rotulo = rotulo.to_string();
    let rotulo_closure = rotulo.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_sender, args| {
        let t0 = Instant::now();
        let rotulo = &rotulo_closure;
        if let Some(args) = args {
            let req = unsafe { args.Request() };
            if let Ok(req) = req {
                let mut pw = PWSTR::null();
                if unsafe { req.Uri(&mut pw) }.is_ok() {
                    let uri = unsafe {
                        let mut fim = pw.0;
                        while *fim != 0 {
                            fim = fim.add(1);
                        }
                        let slice = std::slice::from_raw_parts(pw.0, (fim as usize - pw.0 as usize) / 2);
                        String::from_utf16_lossy(slice)
                    };
                    unsafe { CoTaskMemFree(Some(pw.0 as *const std::ffi::c_void)) };
                    VISTOS.fetch_add(1, Ordering::Relaxed);
                    if deve_bloquear(&uri) {
                        BLOQUEADOS.fetch_add(1, Ordering::Relaxed);
                        if let Some(resp) = resposta_dummy(&env2) {
                            let _ = unsafe { args.SetResponse(&resp) };
                        }
                        log(&format!("BLOQUEADO ({rotulo}): {uri}"));
                    }
                }
            }
        }
        TEMPO_TOTAL_NS.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
        Ok(())
    }));
    let mut token: i64 = 0;
    match unsafe { webview.add_WebResourceRequested(&handler, &mut token) } {
        Ok(()) => log(&format!("interceptação nativa registrada em {rotulo} (token={token})")),
        Err(e) => log(&format!("ERRO add_WebResourceRequested em {rotulo}: {e:?}")),
    }
    let curinga = HSTRING::from("*");
    match unsafe { webview.AddWebResourceRequestedFilter(&curinga, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL) } {
        Ok(()) => log(&format!("filtro '*' registrado em {rotulo}")),
        Err(e) => log(&format!("ERRO filtro em {rotulo}: {e:?}")),
    }
}

fn init_script(rotulo: &str) -> String {
    format!(
        r#"
        window.__fase0 = "{rotulo}";
        document.addEventListener("DOMContentLoaded", function () {{
            document.title = "FASE0-INIT-OK::{rotulo}";
            var d = document.createElement("div");
            d.id = "fase0-banner";
            d.textContent = "FASE0 init script rodou antes da pagina: {rotulo}";
            d.style.cssText = "position:fixed;top:0;left:0;right:0;z-index:99999;background:#7a1fa2;color:#fff;font:14px sans-serif;padding:8px;text-align:center";
            (document.body || document.documentElement).appendChild(d);
        }});
        "#
    )
}

const PAGINA_BLOQUEIO: &str = r#"<!doctype html><html><head><title>pagina-bloqueio</title>
<script src="https://blocked.invalid/tracker.js"></script>
<img src="https://blocked.invalid/pixel.gif" alt="">
</head><body style="font-family:sans-serif">
<h1>Página de teste de bloqueio</h1>
<p>Os subrecursos blocked.invalid devem ser cancelados pela interceptação nativa (ver log).</p>
<script>
  document.title = "bloqueio-page";
  fetch("https://blocked.invalid/api.json").then(function(r){ return r.text(); })
    .then(function(t){ document.title = "bloqueio-fetch-ok:" + t.length; })
    .catch(function(e){ document.title = "bloqueio-fetch-falhou"; });
</script>
</body></html>"#;

fn handler_titulo(rotulo: &'static str) -> impl Fn(String) + 'static {
    move |title: String| log(&format!("[titulo:{rotulo}] {title}"))
}

fn handler_ipc(rotulo: &'static str) -> impl Fn(http::Request<String>) + 'static {
    move |req: http::Request<String>| log(&format!("[ipc:{rotulo}] {}", req.body()))
}

fn nome_evento(ev: &PageLoadEvent) -> &'static str {
    match ev {
        PageLoadEvent::Started => "Started",
        PageLoadEvent::Finished => "Finished",
    }
}

struct Spike {
    webviews: Vec<WebView>,
    rotulos: Vec<&'static str>,
    ativo: usize,
    criado_em: Option<Instant>,
    ultimo_rect: Option<(i32, i32, u32, u32)>,
    aba1_carregou: Arc<AtomicBool>,
    privada_criada: bool,
}

impl Spike {
    fn new() -> Self {
        Self {
            webviews: Vec::new(),
            rotulos: Vec::new(),
            ativo: 0,
            criado_em: None,
            ultimo_rect: None,
            aba1_carregou: Arc::new(AtomicBool::new(false)),
            privada_criada: false,
        }
    }

    fn registrar(&self, wv: &WebView, rotulo: &str) {
        let core = wv.webview();
        let env = wv.environment();
        registrar_interceptacao(&core, &env, rotulo);
    }

    fn criar(&mut self, frame: &mut eframe::Frame) {
        self.criado_em = Some(Instant::now());

        // Aba 1 — normal, example.com. Planta marcador no localStorage do perfil normal.
        let w1 = WebViewBuilder::new()
            .with_id("aba1")
            .with_url("https://example.com")
            .with_initialization_script(init_script("aba1-normal"))
            .with_ipc_handler(handler_ipc("aba1"))
            .with_document_title_changed_handler(handler_titulo("aba1"))
            .with_on_page_load_handler({
                let flag = self.aba1_carregou.clone();
                move |ev, url| {
                    log(&format!("[load:aba1] {} {url}", nome_evento(&ev)));
                    if matches!(ev, PageLoadEvent::Finished) {
                        flag.store(true, Ordering::Relaxed);
                    }
                }
            })
            .build_as_child(&*frame)
            .expect("webview aba1");
        self.registrar(&w1, "aba1");
        self.webviews.push(w1);
        self.rotulos.push("Aba 1 (normal)");

        // Aba 2 — normal, página de bloqueio (subrecursos devem ser cancelados).
        let w2 = WebViewBuilder::new()
            .with_id("aba2")
            .with_html(PAGINA_BLOQUEIO)
            .with_initialization_script(init_script("aba2-bloqueio"))
            .with_ipc_handler(handler_ipc("aba2"))
            .with_document_title_changed_handler(handler_titulo("aba2"))
            .build_as_child(&*frame)
            .expect("webview aba2");
        self.registrar(&w2, "aba2");
        self.webviews.push(w2);
        self.rotulos.push("Aba 2 (bloqueio)");

        log("aba1+aba2 criadas; privada será criada após aba1 terminar de carregar e plantar o marcador.");
    }

    fn criar_privada(&mut self, frame: &mut eframe::Frame) {
        self.privada_criada = true;
        // Ordem deliberada: PRIMEIRO plantar no perfil normal, DEPOIS criar a
        // privada e ler — senão o teste de isolamento não prova nada.
        let _ = self.webviews[0].evaluate_script(
            "localStorage.setItem('marcador','normal-plantado'); window.ipc.postMessage('aba1 plantou marcador');",
        );
        log("marcador plantado na aba1; criando webview privada...");

        // Aba 3 — privada (incognito). Lê o marcador: deve vir null se isolada.
        let w3 = WebViewBuilder::new()
            .with_id("privada")
            .with_url("https://example.com")
            .with_incognito(true)
            .with_initialization_script(init_script("privada-incognito"))
            .with_ipc_handler(handler_ipc("privada"))
            .with_document_title_changed_handler(handler_titulo("privada"))
            .with_on_page_load_handler(|ev, url| {
                log(&format!("[load:privada] {} {url}", nome_evento(&ev)));
            })
            .build_as_child(&*frame)
            .expect("webview privada");
        if let Err(e) = w3.evaluate_script(
            "window.ipc.postMessage('privada-le-marcador=' + String(localStorage.getItem('marcador')));",
        ) {
            log(&format!("evaluate privada falhou: {e:?}"));
        }
        self.registrar(&w3, "privada");
        self.webviews.push(w3);
        self.rotulos.push("Privada (incognito)");

        log("3 webviews criadas (aba1, aba2, privada).");
    }

    fn aplicar_layout(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let rect = ctx.available_rect();
        let sf = ctx.pixels_per_point();
        let _ = frame;
        let x = (rect.min.x * sf).round() as i32;
        let y = (rect.min.y * sf).round() as i32;
        let w = (rect.width() * sf).max(1.0) as u32;
        let h = (rect.height() * sf).max(1.0) as u32;
        if self.ultimo_rect == Some((x, y, w, h)) {
            return;
        }
        self.ultimo_rect = Some((x, y, w, h));
        log(&format!("layout: x={x} y={y} w={w} h={h} sf={sf}"));
        for (i, wv) in self.webviews.iter().enumerate() {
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

impl eframe::App for Spike {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.webviews.is_empty() {
            self.criar(frame);
        }
        if !self.privada_criada && self.aba1_carregou.load(Ordering::Relaxed) {
            self.criar_privada(frame);
            self.ultimo_rect = None;
        }

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (i, rotulo) in self.rotulos.clone().iter().enumerate() {
                    if ui.selectable_label(i == self.ativo, *rotulo).clicked() {
                        self.ativo = i;
                        self.ultimo_rect = None;
                        log(&format!("aba ativa -> {rotulo}"));
                    }
                }
                ui.separator();
                ui.label(format!(
                    "requisições vistas={} bloqueadas={}",
                    VISTOS.load(Ordering::Relaxed),
                    BLOQUEADOS.load(Ordering::Relaxed)
                ));
            });
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            let el = self.criado_em.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            ui.label(format!(
                "FASE0 spike — egui reserva as bordas, WebView2 ocupa o centro. {el}s decorrido(s)."
            ));
        });

        self.aplicar_layout(ctx, frame);

        let secs: u64 = std::env::var("FASE0_SECONDS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        if secs > 0 {
            if let Some(t) = self.criado_em {
                if t.elapsed().as_secs() >= secs {
                    let v = VISTOS.load(Ordering::Relaxed);
                    let med_us = if v > 0 {
                        TEMPO_TOTAL_NS.load(Ordering::Relaxed) as f64 / v as f64 / 1000.0
                    } else {
                        0.0
                    };
                    log(&format!(
                        "auto-encerrando após {secs}s. vistos={v} bloqueados={} tempo_medio_interceptacao_us={med_us:.1}",
                        BLOQUEADOS.load(Ordering::Relaxed)
                    ));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1100.0, 750.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FASE0 spike — brave-like-rust",
        options,
        Box::new(|_cc| Ok(Box::new(Spike::new()))),
    )
}
