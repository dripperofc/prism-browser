//! Núcleo do futuro Shields Engine: decisão pura sobre requisições + estatísticas
//! separadas por perfil. Nada aqui conhece COM/WebView2 — a camada `platform`
//! traduz eventos nativos para cá. Hoje o filtro ativo é o de domínios de teste;
//! listas reais (EasyList/EasyPrivacy) entram como outra implementação desta trait.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::profile::Profile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Block,
}

pub trait RequestFilter: Send + Sync + 'static {
    fn decide(&self, uri: &str) -> Verdict;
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
