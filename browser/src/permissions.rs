//! Lógica de permissões de sites.
//!
//! Fluxo real com a API do Wry (o handler é síncrono e só recebe o `PermissionKind`):
//! 1. se houver decisão salva para (perfil, host atual üzerinden da aba, tipo) → aplica;
//! 2. sem decisão → **nega** e registra um pedido pendente para o usuário decidir
//!    na UI (o site pode pedir de novo depois que ele permitir aqui).
//! Não há como mostrar um prompt modal bloqueante sem travar a thread da WebView —
//! por isso o desenho é "decidir no painel", documentado aqui e na UI.

use wry::PermissionKind;

use crate::profile::Profile;
use crate::storage::Store;

/// Origem completa (esquema + host + porta explícita) de uma URL;
/// "" se não for http(s). É a chave das decisões de permissão persistidas.
pub fn origin_of(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    let (scheme, resto) = if let Some(r) = lower.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = lower.strip_prefix("http://") {
        ("http", r)
    } else {
        return String::new();
    };
    let hostport = resto.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = hostport.rsplit('@').next().unwrap_or(hostport);
    if hostport.is_empty() {
        return String::new();
    }
    format!("{scheme}://{hostport}")
}

/// Host (sem porta/usuário/caminho) de uma URL; "" se não for http(s).
pub fn host_of(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    let resto = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return String::new();
    };
    let hostport = resto.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = hostport.rsplit('@').next().unwrap_or(hostport);
    let host = hostport.split(':').next().unwrap_or(hostport);
    host.trim().to_string()
}

/// Nome estável do tipo de permissão (o `Display` do wry já é kebab-case).
pub fn kind_name(kind: &PermissionKind) -> String {
    kind.to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPermission {
    pub tab_id: String,
    pub profile: Profile,
    pub host: String,
    pub kind: String,
}

/// Decisão efetiva para um pedido novo: salva → usa; senão nega e entra na fila da UI.
pub fn decide(
    store: &Store,
    pending: &mut Vec<PendingPermission>,
    tab_id: &str,
    profile: Profile,
    current_url: &str,
    kind: &PermissionKind,
) -> bool {
    let host = origin_of(current_url);
    let nome = kind_name(kind);
    match store.permission_decision(profile, &host, &nome) {
        Some(allow) => allow,
        None => {
            if !host.is_empty() {
                let p = PendingPermission {
                    tab_id: tab_id.to_string(),
                    profile,
                    host: host.clone(),
                    kind: nome.clone(),
                };
                if !pending.contains(&p) {
                    pending.push(p);
                }
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_de_urls() {
        assert_eq!(
            host_of("https://www.google.com/search?q=x"),
            "www.google.com"
        );
        assert_eq!(host_of("http://user:pass@ex.com:8080/a"), "ex.com");
        assert_eq!(host_of("about:blank"), "");
        assert_eq!(host_of("https://"), "");
    }

    #[test]
    fn origem_completa_distingue_esquema_e_porta() {
        assert_eq!(
            origin_of("https://ex.com:8443/a?b=1"),
            "https://ex.com:8443"
        );
        assert_eq!(origin_of("http://user@ex.com/a"), "http://ex.com");
        assert_eq!(origin_of("about:blank"), "");

        let s = Store::open_in_memory();
        let mut pendentes = Vec::new();
        s.set_permission(Profile::Normal, "https://ex.com", "camera", true)
            .unwrap();
        // mesma origem → permite
        assert!(decide(
            &s,
            &mut pendentes,
            "t",
            Profile::Normal,
            "https://ex.com/x",
            &PermissionKind::Camera
        ));
        // http (outra origem) → nega e enfileira com a origem http
        assert!(!decide(
            &s,
            &mut pendentes,
            "t",
            Profile::Normal,
            "http://ex.com/x",
            &PermissionKind::Camera
        ));
        assert_eq!(pendentes[0].host, "http://ex.com");
    }

    #[test]
    fn sem_decisao_nega_e_enfileira() {
        let s = Store::open_in_memory();
        let mut pendentes = Vec::new();
        let ok = decide(
            &s,
            &mut pendentes,
            "t1",
            Profile::Normal,
            "https://ex.com/",
            &PermissionKind::Camera,
        );
        assert!(!ok);
        assert_eq!(pendentes.len(), 1);
        assert_eq!(pendentes[0].host, "https://ex.com");
        assert_eq!(pendentes[0].kind, "camera");

        // após salvar a decisão, o próximo pedido usa a decisão salva
        s.set_permission(Profile::Normal, "https://ex.com", "camera", true)
            .unwrap();
        let ok2 = decide(
            &s,
            &mut pendentes,
            "t1",
            Profile::Normal,
            "https://ex.com/",
            &PermissionKind::Camera,
        );
        assert!(ok2);
    }

    #[test]
    fn privado_nunca_persiste_decisao() {
        let s = Store::open_in_memory();
        let mut pendentes = Vec::new();
        let ok = decide(
            &s,
            &mut pendentes,
            "p1",
            Profile::Private,
            "https://ex.com/",
            &PermissionKind::Microphone,
        );
        assert!(!ok);
        assert_eq!(
            s.permission_decision(Profile::Private, "ex.com", "microphone"),
            None
        );
        assert_eq!(pendentes.len(), 1);
        assert_eq!(pendentes[0].profile, Profile::Private);
    }
}
