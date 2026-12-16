//! Única camada que conhece a API COM do WebView2 (windows/webview2-com).
//! Responsabilidade: registrar o handler `WebResourceRequested`, traduzir cada
//! requisição para o `RequestFilter` (shields.rs) e aplicar o veredito.
//! Nenhum outro módulo do projeto deve importar tipos COM da WebView2.

use std::sync::Arc;
use std::time::Instant;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Environment, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
};
use webview2_com::WebResourceRequestedEventHandler;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::System::Com::{CoTaskMemFree, IStream};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::log;
use crate::profile::Profile;
use crate::shields::{InterceptStats, RequestFilter, Verdict};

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

pub fn register_interception(
    webview: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    profile: Profile,
    filter: Arc<dyn RequestFilter>,
    stats: Arc<InterceptStats>,
) {
    let env2 = env.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_sender, args| {
        let t0 = Instant::now();
        if let Some(args) = args {
            if let Ok(req) = unsafe { args.Request() } {
                if let Some(uri) = ler_uri(&req) {
                    let bloqueada = matches!(filter.decide(&uri), Verdict::Block);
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
                        log(&format!("BLOQUEADO ({profile:?}): {alvo}"));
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
