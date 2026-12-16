//! Única camada que conhece a API COM do WebView2 (windows/webview2-com).
//! Responsabilidade: registrar o handler `WebResourceRequested`, traduzir cada
//! requisição para o `RequestFilter` (shields.rs) e aplicar o veredito.
//! Nenhum outro módulo do projeto deve importar tipos COM da WebView2.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Environment, COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
};
use webview2_com::WebResourceRequestedEventHandler;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::System::Com::{CoTaskMemFree, IStream};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::log;
use crate::profile::Profile;
use crate::shields::{InterceptStats, RequestFilter, ResourceKind, Verdict};

fn resposta_dummy(
    env: &ICoreWebView2Environment,
) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceResponse> {
    let stream: IStream = unsafe { SHCreateMemStream(Some(&[]))? };
    let ok = HSTRING::from("OK");
    let headers = HSTRING::from("Content-Type: text/plain\r\n");
    unsafe {
        env.CreateWebResourceResponse(&stream, 200, &ok, &headers)
            .ok()
    }
}

fn ler_uri(
    req: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceRequest,
) -> Option<String> {
    let mut pw = PWSTR::null();
    if unsafe { req.Uri(&mut pw) }.is_err() || pw.0.is_null() {
        return None;
    }
    let s = unsafe {
        let mut fim = pw.0;
        while *fim != 0 {
            fim = fim.add(1);
        }
        let slice = std::slice::from_raw_parts(pw.0, (fim as usize - pw.0 as usize) / 2);
        String::from_utf16_lossy(slice)
    };
    unsafe { CoTaskMemFree(Some(pw.0 as *const std::ffi::c_void)) };
    Some(s)
}

/// Configuração viva da interceptação (lida a cada requisição; mudar a
/// configuração nas Settings vale para as abas já abertas).
pub struct InterceptConfig {
    pub block_third_party_cookies: Arc<AtomicBool>,
    /// URL do documento principal da aba (para decidir o que é "terceiro").
    pub top_url: Arc<dyn Fn() -> String + Send + Sync + 'static>,
}

/// Domínio-base aproximado: últimos dois rótulos (`cdn.site.com` → `site.com`).
fn dominio_base(host: &str) -> String {
    let partes: Vec<&str> = host.split('.').collect();
    if partes.len() <= 2 {
        host.to_string()
    } else {
        format!("{}.{}", partes[partes.len() - 2], partes[partes.len() - 1])
    }
}

/// Verdadeiro quando `url` é de outro domínio que não o da página principal
/// (subdomínios do mesmo domínio-base contam como primeiro — escopo de cookie).
pub fn eh_terceiro(url: &str, top_url: &str) -> bool {
    let h = crate::permissions::host_of(url);
    let t = crate::permissions::host_of(top_url);
    if h.is_empty() || t.is_empty() {
        return false;
    }
    dominio_base(&h) != dominio_base(&t)
}

/// Mapeia o contexto do recurso do WebView2 para o nosso ResourceKind.
/// O enum é apenas repr-transparente; usamos o Debug formatado como chave.
fn resource_kind_of(
    args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceRequestedEventArgs,
) -> Option<ResourceKind> {
    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT(0);
    unsafe { args.ResourceContext(&mut ctx) }.ok()?;
    // Valores do enum COREWEBVIEW2_WEB_RESOURCE_CONTEXT (bindings webview2-com-sys).
    Some(match ctx.0 {
        1 => ResourceKind::Document,
        2 => ResourceKind::Stylesheet,
        3 => ResourceKind::Image,
        4 => ResourceKind::Media,
        5 => ResourceKind::Font,
        6 => ResourceKind::Script,
        7 | 8 => ResourceKind::Xhr,
        11 => ResourceKind::WebSocket,
        _ => ResourceKind::Other,
    })
}

fn ler_cookie_presente(
    req: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceRequest,
) -> bool {
    // Contains (sem PWSTR/liberação manual) — GetHeader com free manual dentro
    // do callback travou a navegação na prova com cookie presente.
    let Ok(headers) = (unsafe { req.Headers() }) else {
        return false;
    };
    let nome = HSTRING::from("Cookie");
    let mut presente = windows::core::BOOL(0);
    unsafe { headers.Contains(&nome, &mut presente) }.is_ok() && presente.as_bool()
}

pub fn register_interception(
    webview: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    profile: Profile,
    filter: Arc<dyn RequestFilter>,
    stats: Arc<InterceptStats>,
    cfg: InterceptConfig,
) {
    let env2 = env.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_sender, args| {
        let t0 = Instant::now();
        if let Some(args) = args {
            if let Ok(req) = unsafe { args.Request() } {
                if let Some(uri) = ler_uri(&req) {
                    let top = (cfg.top_url)();
                    let mut bloqueada = matches!(
                        filter.decide_ctx(&uri, &top, resource_kind_of(&args)),
                        Verdict::Block
                    );
                    let mut motivo = if bloqueada { "filtro" } else { "" };
                    if !bloqueada && cfg.block_third_party_cookies.load(Ordering::Relaxed) {
                        if eh_terceiro(&uri, &top) && ler_cookie_presente(&req) {
                            bloqueada = true;
                            motivo = "cookie-terceiros";
                        }
                    }
                    stats.record(profile, t0.elapsed().as_nanos() as u64, bloqueada);
                    if bloqueada {
                        if let Some(resp) = resposta_dummy(&env2) {
                            let _ = unsafe { args.SetResponse(&resp) };
                        }
                        let alvo = if profile.is_private() {
                            crate::permissions::host_of(&uri)
                        } else {
                            uri.clone()
                        };
                        log(&format!("BLOQUEADO ({profile:?}/{motivo}): {alvo}"));
                    }
                    return Ok(());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terceiro_so_quando_dominio_diferente() {
        assert!(eh_terceiro(
            "https://ads.tracker.com/p.js",
            "https://news.site.com/"
        ));
        assert!(!eh_terceiro(
            "https://news.site.com/app.js",
            "https://news.site.com/"
        ));
        assert!(!eh_terceiro(
            "https://cdn.site.com/app.js",
            "https://www.site.com/"
        )); // subdomínios relacionados
        assert!(!eh_terceiro(
            "https://site.com/app.js",
            "https://www.site.com/"
        ));
        assert!(!eh_terceiro("https://x.com/a.js", "")); // sem página principal conhecida → não bloqueia
        assert!(!eh_terceiro("about:blank", "https://x.com/"));
    }
}
