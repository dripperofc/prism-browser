//! Escada de níveis de zoom por aba (mesmos degraus dos navegadores comuns).

pub const LEVELS: &[f64] = &[
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

pub fn clamp_level(v: f64) -> f64 {
    v.clamp(0.25, 5.0)
}

pub fn next_level(atual: f64) -> Option<f64> {
    LEVELS.iter().copied().find(|n| *n > atual + 1e-9)
}

pub fn prev_level(atual: f64) -> Option<f64> {
    LEVELS.iter().copied().rev().find(|n| *n < atual - 1e-9)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escada_sobe_e_desce() {
        assert_eq!(next_level(1.0), Some(1.1));
        assert_eq!(prev_level(1.0), Some(0.9));
        assert_eq!(next_level(0.97), Some(1.0));
        assert_eq!(prev_level(1.03), Some(1.0));
        assert_eq!(next_level(5.0), None);
        assert_eq!(prev_level(0.25), None);
        assert_eq!(clamp_level(9.0), 5.0);
        assert_eq!(clamp_level(0.1), 0.25);
    }
}
