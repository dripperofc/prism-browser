//! Núcleo do futuro Shields Engine: decisão pura sobre requisições + estatísticas
//! separadas por perfil. Nada aqui conhece COM/WebView2 — a camada `platform`
//! traduz eventos nativos para cá. Hoje o filtro ativo é o de domínios de teste;
//! listas reais (EasyList/EasyPrivacy) entram como outra implementação desta trait.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use crate::profile::Profile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Block,
}

/// Tipo de recurso da requisição (do enum do WebView2, via platform).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    Script,
    Image,
    Stylesheet,
    Media,
    Font,
    Xhr,
    WebSocket,
    Document,
    Other,
}

impl ResourceKind {
    pub fn from_option_name(name: &str) -> Option<ResourceKind> {
        match name.trim().to_ascii_lowercase().as_str() {
            "script" => Some(ResourceKind::Script),
            "image" => Some(ResourceKind::Image),
            "stylesheet" => Some(ResourceKind::Stylesheet),
            "media" => Some(ResourceKind::Media),
            "font" => Some(ResourceKind::Font),
            "xmlhttprequest" | "fetch" => Some(ResourceKind::Xhr),
            "websocket" => Some(ResourceKind::WebSocket),
            "document" | "subdocument" => Some(ResourceKind::Document),
            "other" => Some(ResourceKind::Other),
            _ => None,
        }
    }
}

pub trait RequestFilter: Send + Sync + 'static {
    fn decide(&self, uri: &str) -> Verdict;

    /// Decisão com contexto (página principal + tipo de recurso), quando disponível.
    fn decide_ctx(&self, uri: &str, _top_url: &str, _rtype: Option<ResourceKind>) -> Verdict {
        self.decide(uri)
    }
}

/// Filtro provisório da Fase 1: bloqueia só os domínios usados nos testes
/// automatizados. Não é um bloqueador de anúncios — é o lugar onde ele vai morar.
pub struct TestDomainFilter;

const TEST_DOMAINS: [&str; 2] = ["blocked.invalid", "tracker.fase0.test"];

impl RequestFilter for TestDomainFilter {
    fn decide(&self, uri: &str) -> Verdict {
        if TEST_DOMAINS.iter().any(|d| uri.contains(d)) {
            Verdict::Block
        } else {
            Verdict::Allow
        }
    }
}

/// Contadores de interceptação por perfil (normal × privado nunca se misturam).
#[derive(Default)]
pub struct InterceptStats {
    seen: [AtomicUsize; 2],
    blocked: [AtomicUsize; 2],
    total_ns: [AtomicU64; 2],
}

impl InterceptStats {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, profile: Profile, elapsed_ns: u64, blocked: bool) {
        let i = profile.index();
        self.seen[i].fetch_add(1, Ordering::Relaxed);
        self.total_ns[i].fetch_add(elapsed_ns, Ordering::Relaxed);
        if blocked {
            self.blocked[i].fetch_add(1, Ordering::Relaxed);
        }
    }

    /// (vistos, bloqueados, tempo_médio_µs_por_requisição) do perfil.
    pub fn snapshot(&self, profile: Profile) -> (usize, usize, f64) {
        let i = profile.index();
        let seen = self.seen[i].load(Ordering::Relaxed);
        let blocked = self.blocked[i].load(Ordering::Relaxed);
        let avg_us = if seen > 0 {
            self.total_ns[i].load(Ordering::Relaxed) as f64 / seen as f64 / 1000.0
        } else {
            0.0
        };
        (seen, blocked, avg_us)
    }
}

// ---------- motor de filtros (subset documentado de EasyList) ----------
//
// Suportado de propósito (e testado):
// - comentários `!`, cabeçalhos `[Adblock Plus ...]`;
// - âncoras de domínio `||dominio.com^` (incl. subdomínios; `*.dominio.com` equivale);
// - âncora de início `|https://exemplo.com/...`;
// - substrings e padrões com `*` (segmentos em ordem);
// - exceções `@@...` (valem antes dos bloqueios);
// - tipos de recurso nas opções `$script,image,...` (nomes reconhecidos acima).
// NÃO suportado (ignorado conscientemente): opções `domain=`, `third-party`,
// `elemhide`, sintaxe cosmética (`##`), regex `/.../`, `^` como separador
// genérico no meio do padrão (é removido), `$permissions`, etc.
// A lista é tratada como NÃO confiável: parser defensivo, sem eval/regex.

#[derive(Clone, Debug)]
enum RuleKind {
    Domain(String),
    Prefix(String),
    Segments(Vec<String>),
}

#[derive(Clone, Debug)]
struct FilterRule {
    kind: RuleKind,
    types: Vec<ResourceKind>,
}

#[derive(Clone, Default, Debug)]
pub struct FilterEngine {
    block: Vec<FilterRule>,
    allow: Vec<FilterRule>,
}

fn compilar(pattern_raw: &str, types: Vec<ResourceKind>) -> Option<FilterRule> {
    let pattern = pattern_raw.trim();
    if pattern.is_empty() {
        return None;
    }
    let kind = if let Some(resto) = pattern.strip_prefix("||") {
        let dom = resto
            .split(['/', '^', ':'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let dom = dom.strip_prefix("*.").unwrap_or(&dom).to_string();
        if dom.is_empty() {
            return None;
        }
        RuleKind::Domain(dom)
    } else if let Some(resto) = pattern.strip_prefix('|') {
        let p = resto.trim_end_matches('^').to_string();
        if p.is_empty() {
            return None;
        }
        RuleKind::Prefix(p)
    } else if pattern.contains('*') {
        let segs: Vec<String> = pattern
            .split('*')
            .map(|s| s.replace('^', ""))
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .collect();
        if segs.is_empty() {
            return None;
        }
        RuleKind::Segments(segs)
    } else {
        let p = pattern.replace('^', "").to_ascii_lowercase();
        if p.is_empty() {
            return None;
        }
        RuleKind::Segments(vec![p])
    };
    Some(FilterRule { kind, types })
}

impl FilterEngine {
    pub fn parse(text: &str) -> Self {
        let mut engine = FilterEngine::default();
        for linha in text.lines() {
            let l = linha.trim();
            if l.is_empty() || l.starts_with('!') || l.starts_with('[') {
                continue;
            }
            let (negada, resto) = match l.strip_prefix("@@") {
                Some(r) => (true, r),
                None => (false, l),
            };
            let (pattern, types) = match resto.split_once('$') {
                Some((p, opts)) => {
                    let types = opts
                        .split(',')
                        .filter_map(|o| {
                            let nome = o.split('=').next().unwrap_or(o);
                            ResourceKind::from_option_name(nome)
                        })
                        .collect();
                    (p, types)
                }
                None => (resto, Vec::new()),
            };
            if let Some(regra) = compilar(pattern, types) {
                if negada {
                    engine.allow.push(regra);
                } else {
                    engine.block.push(regra);
                }
            }
        }
        engine
    }

    fn corresponde(regra: &FilterRule, uri: &str, host: &str, rtype: Option<ResourceKind>) -> bool {
        if !regra.types.is_empty() {
            if let Some(rt) = rtype {
                if !regra.types.contains(&rt) {
                    return false;
                }
            }
        }
        let uri_l = uri.to_ascii_lowercase();
        match &regra.kind {
            RuleKind::Domain(d) => host == d || host.ends_with(&format!(".{d}")),
            RuleKind::Prefix(p) => uri_l.starts_with(&p.to_ascii_lowercase()),
            RuleKind::Segments(segs) => {
                let mut pos = 0usize;
                for s in segs {
                    match uri_l[pos..].find(s.as_str()) {
                        Some(idx) => pos += idx + s.len(),
                        None => return false,
                    }
                }
                true
            }
        }
    }

    pub fn decide_ctx(&self, uri: &str, _top_url: &str, rtype: Option<ResourceKind>) -> Verdict {
        let host = crate::permissions::host_of(uri).to_ascii_lowercase();
        if self
            .allow
            .iter()
            .any(|r| Self::corresponde(r, uri, &host, rtype))
        {
            return Verdict::Allow;
        }
        if self
            .block
            .iter()
            .any(|r| Self::corresponde(r, uri, &host, rtype))
        {
            return Verdict::Block;
        }
        Verdict::Allow
    }

    pub fn rule_count(&self) -> usize {
        self.block.len() + self.allow.len()
    }
}

pub fn load_engine_from_texts(texts: &[String]) -> FilterEngine {
    FilterEngine::parse(&texts.join("\n"))
}

/// Filtro em produção: motor EasyList (recarregável) + exceções por site.
/// Exceção por site = para requisições **daquela página principal**, permite tudo.
pub struct ShieldsFilter {
    pub engine: Arc<RwLock<FilterEngine>>,
    pub site_exceptions: Arc<RwLock<HashSet<String>>>,
}

impl ShieldsFilter {
    pub fn new(engine: FilterEngine) -> Self {
        Self {
            engine: Arc::new(RwLock::new(engine)),
            site_exceptions: Arc::new(RwLock::new(HashSet::new())),
        }
    }

    pub fn set_exceptions(&self, hosts: impl IntoIterator<Item = String>) {
        *self.site_exceptions.write().unwrap() = hosts.into_iter().collect();
    }

    pub fn reload(&self, engine: FilterEngine) {
        *self.engine.write().unwrap() = engine;
    }
}

impl RequestFilter for ShieldsFilter {
    fn decide(&self, uri: &str) -> Verdict {
        self.engine.read().unwrap().decide_ctx(uri, "", None)
    }

    fn decide_ctx(&self, uri: &str, top_url: &str, rtype: Option<ResourceKind>) -> Verdict {
        let top_host = crate::permissions::host_of(top_url);
        if !top_host.is_empty() && self.site_exceptions.read().unwrap().contains(&top_host) {
            return Verdict::Allow;
        }
        self.engine.read().unwrap().decide_ctx(uri, top_url, rtype)
    }
}

/// Baixa uma lista via `curl` do sistema para um arquivo temporário, valida
/// (tamanho + contagem de regras) e só então promove ao destino final.
/// Pensado para rodar em thread separada — nunca na thread da UI.
pub fn download_filter_list(url: &str, dest: &std::path::Path) -> Result<usize, String> {
    if !crate::url::validate_navigation_url(url) {
        return Err(format!("URL de lista inválida: {url}"));
    }
    if let Some(pai) = dest.parent() {
        std::fs::create_dir_all(pai).map_err(|e| format!("criar pasta de listas: {e}"))?;
    }
    let tmp = dest.with_extension("tmp-download");
    let status = std::process::Command::new("curl")
        .args(["-fsSL", "--max-time", "60", "-o"])
        .arg(&tmp)
        .arg("--")
        .arg(url)
        .status()
        .map_err(|e| format!("curl indisponível: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("curl falhou ({status}) para {url}"));
    }
    let bytes = std::fs::read(&tmp).map_err(|e| format!("ler download temporário: {e}"))?;
    if bytes.is_empty() || bytes.len() > 20_000_000 {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "tamanho de lista inesperado: {} bytes",
            bytes.len()
        ));
    }
    let texto = String::from_utf8_lossy(&bytes).into_owned();
    let count = FilterEngine::parse(&texto).rule_count();
    if count == 0 {
        let _ = std::fs::remove_file(&tmp);
        return Err("lista baixada não contém regras reconhecidas".to_string());
    }
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&tmp, dest).map_err(|e| format!("promover lista: {e}"))?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtro_de_teste_bloqueia_e_libera() {
        let f = TestDomainFilter;
        assert_eq!(f.decide("https://blocked.invalid/t.js"), Verdict::Block);
        assert_eq!(f.decide("https://tracker.fase0.test/x"), Verdict::Block);
        assert_eq!(f.decide("https://www.google.com/"), Verdict::Allow);
    }

    #[test]
    fn stats_separadas_por_perfil() {
        let s = InterceptStats::new();
        s.record(Profile::Normal, 2000, true);
        s.record(Profile::Normal, 4000, false);
        s.record(Profile::Private, 1000, false);

        let (vn, bn, avg_n) = s.snapshot(Profile::Normal);
        let (vp, bp, avg_p) = s.snapshot(Profile::Private);
        assert_eq!((vn, bn), (2, 1));
        assert_eq!((vp, bp), (1, 0));
        assert!((avg_n - 3.0).abs() < 1e-9);
        assert!((avg_p - 1.0).abs() < 1e-9);
    }
}

#[cfg(test)]
mod engine_tests {
    use super::*;

    const LISTA: &str = "! comentario\n[Adblock Plus 2.0]\n||ads.example.com^\n||good.ads.example.com^\n@@||good.ads.example.com^\n/tracker.js$script\n|https://exata.com/banner\n*pixel*sn.gif^\n";

    #[test]
    fn parser_e_decisao() {
        let e = FilterEngine::parse(LISTA);
        assert_eq!(e.rule_count(), 6);
        assert_eq!(
            e.decide_ctx("https://ads.example.com/b.js", "", None),
            Verdict::Block
        );
        assert_eq!(
            e.decide_ctx("https://sub.ads.example.com/b.js", "", None),
            Verdict::Block
        );
        // exceção vence o bloqueio genérico do domínio
        assert_eq!(
            e.decide_ctx("https://good.ads.example.com/b.js", "", None),
            Verdict::Allow
        );
        // tipo script
        assert_eq!(
            e.decide_ctx(
                "https://site.com/tracker.js",
                "",
                Some(ResourceKind::Script)
            ),
            Verdict::Block
        );
        assert_eq!(
            e.decide_ctx("https://site.com/tracker.js", "", Some(ResourceKind::Image)),
            Verdict::Allow
        );
        // prefixo exato
        assert_eq!(
            e.decide_ctx("https://exata.com/bannerxyz", "", None),
            Verdict::Block
        );
        assert_eq!(
            e.decide_ctx("https://outra.com/banner", "", None),
            Verdict::Allow
        );
        // segmentos com curinga
        assert_eq!(
            e.decide_ctx("https://c.com/pixel-1-sn.gif", "", None),
            Verdict::Block
        );
        assert_eq!(
            e.decide_ctx("https://c.com/sn-pixel.gif", "", None),
            Verdict::Allow
        );
    }

    #[test]
    fn excecao_por_site_libera_a_pagina_inteira() {
        let f = ShieldsFilter::new(FilterEngine::parse("||ads.example.com^\n"));
        f.set_exceptions(["site.com".to_string()]);
        assert_eq!(
            f.decide_ctx("https://ads.example.com/x.js", "https://site.com/", None),
            Verdict::Allow
        );
        assert_eq!(
            f.decide_ctx("https://ads.example.com/x.js", "https://outro.com/", None),
            Verdict::Block
        );
    }
}
