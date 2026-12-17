//! Normalização e validação de URLs digitadas, links e mensagens IPC.
//! Regra central: navegação só acontece para http/https — qualquer outro
//! esquema (`javascript:`, `file:`, `data:`, …) é rejeitado antes do load.

pub const MAX_URL_LEN: usize = 8192;

pub fn encode_component(s: &str) -> String {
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

/// Prefixo de busca por mecanismo ("brave" | "google" | "ddg" | "bing";
/// desconhecido → Brave, o mecanismo padrão do Prism).
pub fn search_prefix(engine: &str) -> &'static str {
    match engine {
        "google" => "https://www.google.com/search?q=",
        "ddg" => "https://duckduckgo.com/?q=",
        "bing" => "https://www.bing.com/search?q=",
        _ => "https://search.brave.com/search?q=",
    }
}

/// Converte a entrada do usuário (endereço ou texto de busca) numa URL http(s).
pub fn normalize_input(input: &str) -> String {
    normalize_with_engine(input, "brave")
}

#[allow(dead_code)] // biblioteca para testes/chamadores simples; o manager usa a versão _custom
pub fn normalize_with_engine(input: &str, engine: &str) -> String {
    normalize_with_engine_custom(input, engine, "")
}

pub fn normalize_with_engine_custom(input: &str, engine: &str, custom_template: &str) -> String {
    let t = input.trim();
    if t.is_empty() {
        return "about:blank".to_string();
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return t.to_string();
    }
    if !t.contains(char::is_whitespace) && t.contains('.') && !t.contains("://") {
        return format!("https://{t}");
    }
    search_url(engine, custom_template, t)
}

/// Monta a URL de busca. Com mecanismo "custom" e template preenchido,
/// `{query}` é substituído (ou o termo codificado é anexado ao fim).
pub fn search_url(engine: &str, custom_template: &str, query: &str) -> String {
    let q = encode_component(query);
    if engine == "custom" && !custom_template.trim().is_empty() {
        let t = custom_template.trim();
        if t.contains("{query}") {
            return t.replace("{query}", &q);
        }
        return format!("{t}{q}");
    }
    format!("{}{}", search_prefix(engine), q)
}

/// Aceita somente http/https com host não-vazio, sem espaços/controles, dentro
/// do limite de tamanho. Usado para tudo que vem de fora (barra de endereço,
/// IPC da home, window.open roteado, recentes/favoritos clicados).
pub fn validate_navigation_url(url: &str) -> bool {
    let u = url.trim();
    if u.is_empty() || u.len() > MAX_URL_LEN {
        return false;
    }
    if u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let lower = u.to_ascii_lowercase();
    let resto = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return false;
    };
    if resto.is_empty() {
        return false;
    }
    // Host = até /, ? ou #; não pode ser vazio nem só pontos.
    let host = resto.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && host.trim_matches('.').len() > 0 && !host.contains("..")
}

/// Parse estrito das mensagens da ponte JS→Rust aceitas hoje: apenas `nav:<url>`
/// com URL válida. Qualquer outro formato é ignorado pela casca.
pub fn parse_ipc_nav(msg: &str) -> Option<String> {
    let rest = msg.strip_prefix("nav:")?.trim();
    if rest.is_empty() || !validate_navigation_url(rest) {
        return None;
    }
    Some(rest.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_endereco_e_busca() {
        assert_eq!(normalize_input("github.com"), "https://github.com");
        assert_eq!(
            normalize_input("https://example.com/x"),
            "https://example.com/x"
        );
        assert_eq!(
            normalize_input("rust browser"),
            "https://search.brave.com/search?q=rust%20browser"
        );
        assert_eq!(normalize_input("   "), "about:blank");
    }

    #[test]
    fn normalize_com_motor_escolhido() {
        assert_eq!(
            normalize_with_engine("rust", "ddg"),
            "https://duckduckgo.com/?q=rust"
        );
        assert_eq!(
            normalize_with_engine("rust", "desconhecido"),
            "https://search.brave.com/search?q=rust"
        );
        assert_eq!(
            normalize_with_engine("rust", "brave"),
            "https://search.brave.com/search?q=rust"
        );
    }

    #[test]
    fn busca_personalizada() {
        assert_eq!(
            normalize_with_engine_custom("rust lang", "custom", "https://ex.com/?q={query}"),
            "https://ex.com/?q=rust%20lang"
        );
        assert_eq!(
            normalize_with_engine_custom("rust", "custom", "https://ex.com/?q="),
            "https://ex.com/?q=rust"
        );
        // custom vazio cai para o Brave (padrão)
        assert_eq!(
            normalize_with_engine_custom("rust", "custom", ""),
            "https://search.brave.com/search?q=rust"
        );
        // URL digitada não vira busca
        assert_eq!(
            normalize_with_engine_custom("github.com", "custom", "https://ex.com/?q={query}"),
            "https://github.com"
        );
    }

    #[test]
    fn valida_apenas_http_com_host() {
        assert!(validate_navigation_url("https://www.google.com/"));
        assert!(validate_navigation_url("http://example.com:8080/a?b=c#d"));
        assert!(!validate_navigation_url("https://"));
        assert!(!validate_navigation_url("javascript:alert(1)"));
        assert!(!validate_navigation_url("file:///C:/Windows/win.ini"));
        assert!(!validate_navigation_url("data:text/html,<h1>x</h1>"));
        assert!(!validate_navigation_url("https://exa mple.com"));
        assert!(!validate_navigation_url("https://.."));
        assert!(!validate_navigation_url(
            &"https://a.b/".to_string().repeat(2000)
        ));
    }

    #[test]
    fn ipc_so_aceita_nav_valido() {
        assert_eq!(
            parse_ipc_nav("nav:https://www.google.com"),
            Some("https://www.google.com".to_string())
        );
        assert_eq!(parse_ipc_nav("nav:javascript:alert(1)"), None);
        assert_eq!(parse_ipc_nav("nav:file:///etc/passwd"), None);
        assert_eq!(parse_ipc_nav("nav:"), None);
        assert_eq!(parse_ipc_nav("outra-coisa:https://x.com"), None);
        assert_eq!(parse_ipc_nav(""), None);
    }
}
