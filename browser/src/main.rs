#![windows_subsystem = "windows"]
// MVP navegável (Fase 1 inicial): casca eframe/egui + WebView2 via wry.
// Abas (normal/privada), barra de endereço com busca, voltar/avançar/reload,
// histórico e favoritos persistidos em JSON local, interceptação nativa COM
// registrada (bloqueio real de listas é a Fase 2 — aqui só domínios de teste).

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui;
use serde::{Deserialize, Serialize};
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

fn log(msg: &str) {
    println!("[browser] {msg}");
    let _ = std::io::stdout().flush();
}

// ---------- interceptação nativa (mesma prova da Fase 0) ----------

const DOMINIOS_BLOQUEADOS_TESTE: [&str; 2] = ["blocked.invalid", "tracker.fase0.test"];

fn resposta_dummy(
    env: &ICoreWebView2Environment,
) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceResponse> {
    let stream: IStream = unsafe { SHCreateMemStream(Some(&[]))? };
    let ok = HSTRING::from("OK");
    let headers = HSTRING::from("Content-Type: text/plain\r\n");
    unsafe { env.CreateWebResourceResponse(&stream, 200, &ok, &headers).ok() }
}

fn registrar_interceptacao(webview: &ICoreWebView2, env: &ICoreWebView2Environment) {
    let env2 = env.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            if let Ok(req) = unsafe { args.Request() } {
                let mut pw = PWSTR::null();
                if unsafe { req.Uri(&mut pw) }.is_ok() {
                    let uri = unsafe {
                        let mut fim = pw.0;
                        while *fim != 0 {
                            fim = fim.add(1);
                        }
                        let slice =
                            std::slice::from_raw_parts(pw.0, (fim as usize - pw.0 as usize) / 2);
                        String::from_utf16_lossy(slice)
                    };
                    unsafe { CoTaskMemFree(Some(pw.0 as *const std::ffi::c_void)) };
                    VISTOS.fetch_add(1, Ordering::Relaxed);
                    if DOMINIOS_BLOQUEADOS_TESTE.iter().any(|d| uri.contains(d)) {
                        BLOQUEADOS.fetch_add(1, Ordering::Relaxed);
                        if let Some(resp) = resposta_dummy(&env2) {
                            let _ = unsafe { args.SetResponse(&resp) };
                        }
                        log(&format!("BLOQUEADO (teste): {uri}"));
                    }
                }
            }
        }
        Ok(())
    }));
    let mut token: i64 = 0;
    let _ = unsafe { webview.add_WebResourceRequested(&handler, &mut token) };
    let curinga = HSTRING::from("*");
    let _ = unsafe {
        webview.AddWebResourceRequestedFilter(&curinga, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
    };
}

// ---------- estado compartilhado (handlers das webviews) ----------

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    url: String,
    title: String,
}

#[derive(Clone, Default)]
struct NavInfo {
    url: String,
    title: String,
    loading: bool,
}

#[derive(Default)]
struct Shared {
    nav: HashMap<String, NavInfo>,
    history: Vec<Entry>,
    bookmarks: Vec<Entry>,
    pending: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize, Default)]
struct Persisted {
    history: Vec<Entry>,
    bookmarks: Vec<Entry>,
}

fn data_path() -> PathBuf {
    PathBuf::from("browser-data.json")
}

fn carregar_persistido() -> Persisted {
    match std::fs::read_to_string(data_path()) {
        Ok(txt) => serde_json::from_str(&txt).unwrap_or_default(),
        Err(_) => Persisted::default(),
    }
}

fn salvar(shared: &Shared) {
    let p = Persisted {
        history: shared.history.clone(),
        bookmarks: shared.bookmarks.clone(),
    };
    if let Ok(txt) = serde_json::to_string_pretty(&p) {
        let _ = std::fs::write(data_path(), txt);
    }
}

// ---------- URL ----------

fn encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn normalize(input: &str) -> String {
    let t = input.trim();
    if t.is_empty() {
        return "about:blank".to_string();
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return t.to_string();
    }
    if lower.starts_with("about:") || lower.starts_with("data:") {
        return t.to_string();
    }
    if !t.contains(char::is_whitespace) && t.contains('.') {
        return format!("https://{t}");
    }
    format!("https://www.google.com/search?q={}", encode_component(t))
}

// ---------- página inicial ----------

const START_HTML: &str = r#"<!doctype html><html lang="pt-BR"><head><meta charset="utf-8">
<title>Nova aba</title>
<style>
  *{box-sizing:border-box}
  body{margin:0;min-height:100vh;color:#eef0f3;font-family:"Segoe UI",system-ui,sans-serif;
    background:
      radial-gradient(900px 480px at 50% -8%, rgba(251,84,43,.20), transparent 62%),
      radial-gradient(700px 420px at 88% 108%, rgba(66,133,244,.13), transparent 60%),
      linear-gradient(180deg,#17191e 0%,#101216 100%)}
  .top{display:flex;justify-content:space-between;align-items:center;padding:16px 22px}
  .brand{display:flex;align-items:center;gap:9px;font-weight:600;font-size:14px;color:#c9ced6}
  .brand svg{width:20px;height:20px}
  .stats{display:flex;align-items:center;gap:7px;font-size:12.5px;color:#aeb6c2;
    border:1px solid #2c313a;background:rgba(255,255,255,.04);padding:6px 12px;border-radius:999px}
  .stats b{color:#ff7a52;font-weight:600}
  main{display:flex;flex-direction:column;align-items:center;padding:3.5vh 20px 30px}
  .logo{width:76px;height:76px;border-radius:22px;display:flex;align-items:center;justify-content:center;
    background:linear-gradient(145deg,#ff7a45,#e83a1f);box-shadow:0 14px 36px rgba(232,58,31,.35);margin-bottom:18px}
  .logo svg{width:42px;height:42px}
  h1{font-size:31px;font-weight:700;margin:0;letter-spacing:-.3px}
  h1 .rust{color:#ff7a52}
  #clock{margin:7px 0 0;color:#9aa3b2;font-size:14.5px}
  form{display:flex;gap:8px;width:min(660px,92vw);margin-top:26px;align-items:center}
  select{padding:12px 10px;border-radius:999px;border:1px solid #333945;background:#20242c;color:#c9ced6;
    font-size:13.5px;outline:none;cursor:pointer}
  input{flex:1;padding:14px 20px;border-radius:999px;border:1px solid #333945;background:#20242c;
    color:#eef0f3;font-size:16px;outline:none;box-shadow:0 10px 26px rgba(0,0,0,.28)}
  input:focus{border-color:#ff7a52}
  input::placeholder{color:#6f7887}
  button.go{padding:14px 26px;border-radius:999px;border:0;background:linear-gradient(145deg,#ff7a45,#e83a1f);
    color:#fff;font-size:15px;font-weight:600;cursor:pointer;box-shadow:0 10px 24px rgba(232,58,31,.28)}
  button.go:hover{filter:brightness(1.08)}
  .grid{display:flex;gap:14px;margin-top:34px;flex-wrap:wrap;justify-content:center}
  .tile{display:flex;flex-direction:column;align-items:center;gap:8px;background:none;border:0;cursor:pointer;color:#c9ced6;font-size:13px}
  .tile .ic{width:52px;height:52px;border-radius:16px;display:flex;align-items:center;justify-content:center;
    font-size:21px;font-weight:700;color:#fff;transition:transform .12s ease}
  .tile:hover .ic{transform:translateY(-3px)}
  #recentsWrap{width:min(660px,92vw);margin-top:38px;display:none}
  #recentsWrap h2{font-size:13px;font-weight:600;color:#8b94a5;text-transform:uppercase;letter-spacing:.08em;margin:0 0 10px}
  .rec{display:flex;flex-direction:column;align-items:flex-start;gap:1px;width:100%;text-align:left;
    padding:10px 14px;margin-bottom:6px;border-radius:12px;border:1px solid transparent;background:rgba(255,255,255,.03);
    color:#eef0f3;cursor:pointer}
  .rec:hover{border-color:#333945;background:rgba(255,255,255,.06)}
  .rec small{color:#7d8698;font-size:12px}
  footer{margin-top:auto;padding:18px;color:#5f6879;font-size:12.5px;text-align:center}
  kbd{border:1px solid #333945;border-bottom-width:2px;border-radius:5px;padding:0 5px;font-family:inherit;background:#20242c}
</style></head><body>
<header class="top">
  <div class="brand">
    <svg viewBox="0 0 24 24" fill="none"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" fill='#fb542b'/></svg>
    Prism Browser
  </div>
  <div class="stats">
    <svg width="13" height="13" viewBox="0 0 24 24" fill="none"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" stroke='#ff7a52' stroke-width="2"/></svg>
    <span id="stats">proteção ativa</span>
  </div>
</header>
<main>
  <div class="logo">
    <svg viewBox="0 0 24 24" fill="none"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" fill="white" opacity=".96"/><path d="M9 9.2l3 6.8 3-6.8" stroke='#e83a1f' stroke-width="2.2" stroke-linecap="round"/></svg>
  </div>
  <h1>Prism<span class="rust"> Browser</span></h1>
  <div id="clock"></div>
  <form id="f">
    <select id="engine" title="Mecanismo de busca">
      <option value="google">Google</option>
      <option value="ddg">DuckDuckGo</option>
      <option value="bing">Bing</option>
    </select>
    <input id="q" placeholder="Buscar ou digitar um endereço (ex: github.com)" autofocus>
    <button class="go" type="submit">Buscar</button>
  </form>
  <div class="grid">
    <button class="tile" data-url="https://www.google.com"><span class="ic" style="background:#4285f4">G</span>Google</button>
    <button class="tile" data-url="https://www.youtube.com"><span class="ic" style="background:#ff0033">▶</span>YouTube</button>
    <button class="tile" data-url="https://github.com"><span class="ic" style="background:#2d333b">GH</span>GitHub</button>
    <button class="tile" data-url="https://pt.wikipedia.org"><span class="ic" style="background:#636363">W</span>Wikipedia</button>
    <button class="tile" data-url="https://mail.google.com"><span class="ic" style="background:#34a853">✉</span>Gmail</button>
  </div>
  <section id="recentsWrap"><h2>Visitados recentemente</h2><div id="recents"></div></section>
</main>
<footer>Privado por desenho · histórico só neste computador · pressione <kbd>/</kbd> para buscar</footer>
<script>
  var engines = {
    google: "https://www.google.com/search?q=",
    ddg: "https://duckduckgo.com/?q=",
    bing: "https://www.bing.com/search?q="
  };
  function go(v){
    if(!v) return;
    var url;
    if(/^https?:\/\//i.test(v)) url=v;
    else if(!/\s/.test(v) && v.indexOf('.')>-1) url='https://'+v;
    else url=engines[document.getElementById('engine').value] + encodeURIComponent(v);
    window.ipc.postMessage('nav:'+url);
  }
  document.getElementById('f').addEventListener('submit', function(e){
    e.preventDefault(); go(document.getElementById('q').value.trim());
  });
  document.querySelectorAll('.tile').forEach(function(b){
    b.addEventListener('click', function(){ window.ipc.postMessage('nav:'+b.dataset.url); });
  });
  document.addEventListener('keydown', function(e){
    var q = document.getElementById('q');
    if(e.key === '/' && document.activeElement !== q){ e.preventDefault(); q.focus(); q.select(); }
  });
  function tick(){
    var d = new Date(), h = d.getHours();
    var g = h < 12 ? "Bom dia" : (h < 18 ? "Boa tarde" : "Boa noite");
    document.getElementById('clock').textContent =
      g + " · " + d.toLocaleTimeString("pt-BR", {hour: "2-digit", minute: "2-digit"});
  }
  tick(); setInterval(tick, 20000);
  window.__homeData = function(data){
    document.getElementById('stats').innerHTML =
      "<b>" + data.blocked + "</b> bloqueadas · " + data.seen + " requisições verificadas";
    var wrap = document.getElementById('recentsWrap');
    var box = document.getElementById('recents');
    box.innerHTML = "";
    if(data.recents && data.recents.length){
      wrap.style.display = "block";
      data.recents.forEach(function(r){
        var b = document.createElement('button');
        b.className = 'rec';
        var t = document.createElement('span'); t.textContent = r.title || r.url;
        var s = document.createElement('small'); s.textContent = r.url;
        b.appendChild(t); b.appendChild(s);
        b.addEventListener('click', function(){ window.ipc.postMessage('nav:' + r.url); });
        box.appendChild(b);
      });
    }
  };
</script></body></html>"#;

// ---------- abas ----------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Normal,
    Privada,
}

enum Destino {
    Start,
    Url(String),
}

const NIVEIS_ZOOM: &[f64] = &[
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

struct Tab {
    id: String,
    wv: WebView,
    kind: Kind,
    is_start: bool,
    zoom: f64,
}

struct App {
    tabs: Vec<Tab>,
    ativo: usize,
    shared: Arc<Mutex<Shared>>,
    addr: String,
    show_hist: bool,
    show_fav: bool,
    contador: usize,
    criado_em: Option<Instant>,
    ultimo_rect: Option<(i32, i32, u32, u32)>,
    ultimo_push_home: Option<Instant>,
    autotest_zoom_done: bool,
}

impl App {
    fn new() -> Self {
        let p = carregar_persistido();
        Self {
            tabs: Vec::new(),
            ativo: 0,
            shared: Arc::new(Mutex::new(Shared {
                history: p.history,
                bookmarks: p.bookmarks,
                ..Default::default()
            })),
            addr: String::new(),
            show_hist: false,
            show_fav: false,
            contador: 0,
            criado_em: None,
            ultimo_rect: None,
            ultimo_push_home: None,
            autotest_zoom_done: false,
        }
    }

    fn aplicar_zoom(&mut self, idx: usize, valor: f64) {
        let valor = valor.clamp(0.25, 5.0);
        self.tabs[idx].zoom = valor;
        match self.tabs[idx].wv.zoom(valor) {
            Ok(()) => log(&format!("zoom [{}] = {:.0}%", self.tabs[idx].id, valor * 100.0)),
            Err(e) => log(&format!("zoom falhou: {e:?}")),
        }
    }

    fn zoom_passos(&mut self, idx: usize, dir: i32) {
        let atual = self.tabs[idx].zoom;
        let alvo = if dir > 0 {
            NIVEIS_ZOOM.iter().copied().find(|n| *n > atual + 1e-9)
        } else {
            NIVEIS_ZOOM.iter().copied().rev().find(|n| *n < atual - 1e-9)
        };
        if let Some(n) = alvo {
            self.aplicar_zoom(idx, n);
        }
    }

    fn navegar(&mut self, idx: usize, entrada: &str) {
        let url = normalize(entrada);
        self.tabs[idx].is_start = false;
        log(&format!("navegar [{}]: {url}", self.tabs[idx].id));
        match self.tabs[idx].wv.load_url(&url) {
            Ok(()) => {}
            Err(e) => log(&format!("load_url falhou: {e:?}")),
        }
        self.ultimo_rect_none();
    }

    fn ultimo_rect_none(&self) {
        // layout é reaplicado todo frame quando muda; navegação não muda o rect.
    }

    fn criar_aba(&mut self, frame: &mut eframe::Frame, kind: Kind, destino: Destino) -> usize {
        self.contador += 1;
        let prefixo = if kind == Kind::Privada { "p" } else { "t" };
        let id = format!("{prefixo}{}", self.contador);
        let shared_ipc = self.shared.clone();
        let shared_title = self.shared.clone();
        let shared_load = self.shared.clone();
        let id_ipc = id.clone();
        let id_load = id.clone();
        let id_title = id.clone();
        let eh_privada = kind == Kind::Privada;

        let mut b = WebViewBuilder::new()
            .with_id(Box::leak(id.clone().into_boxed_str()) as &str)
            .with_ipc_handler(move |req: http::Request<String>| {
                let corpo = req.body().clone();
                if let Ok(mut s) = shared_ipc.lock() {
                    s.pending.push((id_ipc.clone(), corpo));
                }
            })
            .with_document_title_changed_handler(move |title: String| {
                if let Ok(mut s) = shared_title.lock() {
                    s.nav.entry(id_title.clone()).or_default().title = title;
                }
            })
            .with_on_page_load_handler(move |ev, url| {
                let finished = matches!(ev, PageLoadEvent::Finished);
                let mut salvar_depois = false;
                if let Ok(mut s) = shared_load.lock() {
                    let info = s.nav.entry(id_load.clone()).or_default();
                    info.url = url.clone();
                    info.loading = !finished;
                    if finished && !eh_privada && (url.starts_with("http://") || url.starts_with("https://")) {
                        let titulo = info.title.clone();
                        let duplicado = s.history.last().map(|e| e.url == url).unwrap_or(false);
                        if !duplicado {
                            s.history.push(Entry { url: url.clone(), title: titulo });
                            salvar_depois = true;
                        }
                    }
                    if salvar_depois {
                        salvar(&s);
                    }
                }
                let nome_ev = if finished { "Finished" } else { "Started" };
                log(&format!("[load:{id_load}] {nome_ev} {url}"));
            });

        let is_start = matches!(destino, Destino::Start);
        b = match destino {
            Destino::Start => b.with_html(START_HTML),
            Destino::Url(u) => b.with_url(u),
        };
        if eh_privada {
            b = b.with_incognito(true);
        }

        let wv = b.build_as_child(&*frame).expect("criar webview");
        registrar_interceptacao(&wv.webview(), &wv.environment());
        self.tabs.push(Tab { id: id.clone(), wv, kind, is_start, zoom: 1.0 });
        self.ultimo_rect = None;
        if is_start {
            self.empurrar_home_data();
        }
        self.tabs.len() - 1
    }

    fn fechar_aba(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let t = self.tabs.remove(idx);
        log(&format!("fechando aba {} ({:?})", t.id, t.kind as u8));
        drop(t);
        if self.tabs.is_empty() {
            self.ativo = 0;
        } else if self.ativo >= self.tabs.len() {
            self.ativo = self.tabs.len() - 1;
        } else if idx < self.ativo {
            self.ativo -= 1;
        }
        self.ultimo_rect = None;
    }

    /// Injeta estatísticas e recentes nas abas de início (home) via JS.
    fn empurrar_home_data(&self) {
        let dados = {
            let s = self.shared.lock().unwrap();
            let recentes: Vec<Entry> = s.history.iter().rev().take(6).cloned().collect();
            serde_json::json!({
                "seen": VISTOS.load(Ordering::Relaxed),
                "blocked": BLOQUEADOS.load(Ordering::Relaxed),
                "recents": recentes,
            })
        };
        let js = format!("window.__homeData && window.__homeData({dados});");
        for t in &self.tabs {
            if t.is_start {
                let _ = t.wv.evaluate_script(&js);
            }
        }
    }

    fn processar_pendentes(&mut self) {
        let pendentes: Vec<(String, String)> = {
            let mut s = self.shared.lock().unwrap();
            std::mem::take(&mut s.pending)
        };
        for (tab_id, msg) in pendentes {
            if let Some(rest) = msg.strip_prefix("nav:") {
                if let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) {
                    self.navegar(idx, rest);
                }
            }
        }
    }

    fn aplicar_layout(&mut self, ctx: &egui::Context) {
        let rect = ctx.available_rect();
        let sf = ctx.pixels_per_point();
        let x = (rect.min.x * sf).round() as i32;
        let y = (rect.min.y * sf).round() as i32;
        let w = (rect.width() * sf).max(1.0) as u32;
        let h = (rect.height() * sf).max(1.0) as u32;
        if self.ultimo_rect == Some((x, y, w, h)) {
            return;
        }
        self.ultimo_rect = Some((x, y, w, h));
        for (i, t) in self.tabs.iter().enumerate() {
            if i == self.ativo {
                let _ = t.wv.set_visible(true);
                let _ = t.wv.set_bounds(Rect {
                    position: winit::dpi::Position::Physical(winit::dpi::PhysicalPosition { x, y }),
                    size: winit::dpi::Size::Physical(winit::dpi::PhysicalSize { width: w, height: h }),
                });
            } else {
                let _ = t.wv.set_visible(false);
            }
        }
    }

    fn titulo_aba(&self, idx: usize) -> String {
        let id = &self.tabs[idx].id;
        let s = self.shared.lock().unwrap();
        if let Some(info) = s.nav.get(id) {
            if !info.title.is_empty() {
                return info.title.clone();
            }
            if !info.url.is_empty() {
                return info.url.clone();
            }
        }
        match self.tabs[idx].kind {
            Kind::Privada => "Nova aba privada".to_string(),
            Kind::Normal => "Nova aba".to_string(),
        }
    }

    fn url_atual(&self) -> String {
        if self.tabs.is_empty() {
            return String::new();
        }
        let id = self.tabs[self.ativo].id.clone();
        let s = self.shared.lock().unwrap();
        s.nav.get(&id).map(|i| i.url.clone()).unwrap_or_default()
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.tabs.is_empty() {
            self.criado_em = Some(Instant::now());
            let destino = match std::env::var("BROWSER_AUTOTEST_URL") {
                Ok(u) if !u.trim().is_empty() => {
                    log(&format!("autoteste: primeira aba -> {u}"));
                    Destino::Url(u)
                }
                _ => Destino::Start,
            };
            self.criar_aba(frame, Kind::Normal, destino);
        }
        if !self.autotest_zoom_done {
            if let Ok(v) = std::env::var("BROWSER_AUTOTEST_ZOOM") {
                if let Ok(pct) = v.parse::<f64>() {
                    self.aplicar_zoom(0, pct / 100.0);
                    self.autotest_zoom_done = true;
                }
            }
        }
        self.processar_pendentes();

        // Atualiza a home (stats/recentes) a cada ~2,5s enquanto alguma aba de início existir.
        let deve_push = self.tabs.iter().any(|t| t.is_start)
            && self
                .ultimo_push_home
                .map(|t| t.elapsed() >= std::time::Duration::from_millis(2500))
                .unwrap_or(true);
        if deve_push {
            self.empurrar_home_data();
            self.ultimo_push_home = Some(Instant::now());
        }

        // Atalhos de teclado de zoom (aplicados sobre a aba ativa).
        let (ctrl, mais, menos, zero) = ctx.input(|i| {
            (
                i.modifiers.ctrl,
                i.key_pressed(egui::Key::Equals) || i.key_pressed(egui::Key::Plus),
                i.key_pressed(egui::Key::Minus),
                i.key_pressed(egui::Key::Num0),
            )
        });
        if ctrl && !self.tabs.is_empty() {
            let idx = self.ativo;
            if mais {
                self.zoom_passos(idx, 1);
            } else if menos {
                self.zoom_passos(idx, -1);
            } else if zero {
                self.aplicar_zoom(idx, 1.0);
            }
        }

        let mut fechar: Option<usize> = None;
        let mut zoom_cmd: Option<i32> = None;
        let mut zoom_reset = false;
        let mut nova_normal = false;
        let mut nova_privada = false;
        let mut ir_para: Option<String> = None;
        let mut toggle_fav: Option<String> = None;

        // ---- abas + toolbar ----
        let titulos: Vec<String> = (0..self.tabs.len()).map(|i| self.titulo_aba(i)).collect();
        egui::TopBottomPanel::top("chrome").show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (i, titulo) in titulos.iter().enumerate() {
                    let privado = self.tabs[i].kind == Kind::Privada;
                    let rotulo = if privado { format!("🕶 {titulo}") } else { titulo.clone() };
                    if ui.selectable_label(i == self.ativo, rotulo).clicked() {
                        self.ativo = i;
                        self.ultimo_rect = None;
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
                let idx = self.ativo;
                if !self.tabs.is_empty() {
                    if ui.button("◀").clicked() {
                        let _ = self.tabs[idx].wv.go_back();
                    }
                    if ui.button("▶").clicked() {
                        let _ = self.tabs[idx].wv.go_forward();
                    }
                    if ui.button("⟳").clicked() {
                        let _ = self.tabs[idx].wv.reload();
                    }
                    ui.separator();
                    if ui.button("－").on_hover_text("Diminuir zoom (Ctrl+-)").clicked() {
                        zoom_cmd = Some(-1);
                    }
                    let pct = format!("{:.0}%", self.tabs[idx].zoom * 100.0);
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
                let editing = resp.has_focus();
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ir_para = Some(self.addr.clone());
                }
                if ui.button("Ir").clicked() {
                    ir_para = Some(self.addr.clone());
                }
                let url = self.url_atual();
                let eh_fav = {
                    let s = self.shared.lock().unwrap();
                    s.bookmarks.iter().any(|e| e.url == url)
                };
                if ui.button(if eh_fav { "★" } else { "☆" }).on_hover_text("Favoritar").clicked() {
                    if !url.is_empty() && url.starts_with("http") {
                        toggle_fav = Some(url.clone());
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
                let hist: Vec<Entry> = {
                    let s = self.shared.lock().unwrap();
                    s.history.iter().rev().cloned().collect()
                };
                for e in &hist {
                    let rotulo = if e.title.is_empty() { e.url.clone() } else { e.title.clone() };
                    if ui.button(format!("{rotulo}\n{}", e.url)).clicked() {
                        ir_para = Some(e.url.clone());
                    }
                }
                if ui.button("Limpar histórico").clicked() {
                    let mut s = self.shared.lock().unwrap();
                    s.history.clear();
                    salvar(&s);
                }
            });
        }
        if self.show_fav {
            egui::SidePanel::right("fav").resizable(true).default_width(300.0).show(ctx, |ui| {
                ui.heading("Favoritos");
                let favs: Vec<Entry> = {
                    let s = self.shared.lock().unwrap();
                    s.bookmarks.clone()
                };
                for e in &favs {
                    let rotulo = if e.title.is_empty() { e.url.clone() } else { e.title.clone() };
                    if ui.button(format!("{rotulo}\n{}", e.url)).clicked() {
                        ir_para = Some(e.url.clone());
                    }
                }
            });
        }

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            let carregando = {
                if self.tabs.is_empty() {
                    false
                } else {
                    let id = self.tabs[self.ativo].id.clone();
                    let s = self.shared.lock().unwrap();
                    s.nav.get(&id).map(|i| i.loading).unwrap_or(false)
                }
            };
            ui.label(format!(
                "{}  •  vistos={} bloqueados={}  •  {}",
                if carregando { "carregando…" } else { "pronto" },
                VISTOS.load(Ordering::Relaxed),
                BLOQUEADOS.load(Ordering::Relaxed),
                self.url_atual()
            ));
        });

        if let Some(dir) = zoom_cmd {
            if !self.tabs.is_empty() {
                let idx = self.ativo;
                self.zoom_passos(idx, dir);
            }
        }
        if zoom_reset && !self.tabs.is_empty() {
            let idx = self.ativo;
            self.aplicar_zoom(idx, 1.0);
        }
        if let Some(i) = fechar {
            self.fechar_aba(i);
        }
        if nova_normal {
            let idx = self.criar_aba(frame, Kind::Normal, Destino::Start);
            self.ativo = idx;
        }
        if nova_privada {
            let idx = self.criar_aba(frame, Kind::Privada, Destino::Start);
            self.ativo = idx;
        }
        if let Some(alvo) = ir_para {
            if !self.tabs.is_empty() {
                let idx = self.ativo;
                self.navegar(idx, &alvo);
            }
        }
        if let Some(url) = toggle_fav {
            let mut s = self.shared.lock().unwrap();
            if let Some(pos) = s.bookmarks.iter().position(|e| e.url == url) {
                s.bookmarks.remove(pos);
            } else {
                let titulo = s
                    .nav
                    .get(&self.tabs[self.ativo].id)
                    .map(|i| i.title.clone())
                    .unwrap_or_default();
                s.bookmarks.push(Entry { url, title: titulo });
            }
            salvar(&s);
        }

        self.aplicar_layout(ctx);

        let secs: u64 = std::env::var("BROWSER_QUIT_SECONDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if secs > 0 {
            if let Some(t) = self.criado_em {
                if t.elapsed().as_secs() >= secs {
                    {
                        let s = self.shared.lock().unwrap();
                        for (i, tab) in self.tabs.iter().enumerate() {
                            let (u, ti) = s
                                .nav
                                .get(&tab.id)
                                .map(|n| (n.url.clone(), n.title.clone()))
                                .unwrap_or_default();
                            log(&format!("FINAL aba{i} id={} kind={} url={u} titulo={ti}", tab.id, tab.kind as u8));
                        }
                    }
                    log(&format!(
                        "auto-encerrando após {secs}s. vistos={} bloqueados={}",
                        VISTOS.load(Ordering::Relaxed),
                        BLOQUEADOS.load(Ordering::Relaxed)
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
