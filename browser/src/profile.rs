//! Perfil/contexto de navegação. Toda decisão de privacidade (o que pode ser
//! persistido, quais estatísticas valem) passa por este tipo — não por strings soltas.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Normal,
    Private,
}

impl Profile {
    pub fn as_str(&self) -> &'static str {
        match self {
            Profile::Normal => "normal",
            Profile::Private => "private",
        }
    }

    pub fn parse(s: &str) -> Option<Profile> {
        match s {
            "normal" => Some(Profile::Normal),
            "private" => Some(Profile::Private),
            _ => None,
        }
    }

    /// Índice para vetores de estatísticas por perfil.
    pub fn index(&self) -> usize {
        match self {
            Profile::Normal => 0,
            Profile::Private => 1,
        }
    }

    pub fn is_private(&self) -> bool {
        matches!(self, Profile::Private)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_e_indices() {
        assert_eq!(
            Profile::parse(Profile::Normal.as_str()),
            Some(Profile::Normal)
        );
        assert_eq!(
            Profile::parse(Profile::Private.as_str()),
            Some(Profile::Private)
        );
        assert_eq!(Profile::parse("outro"), None);
        assert_ne!(Profile::Normal.index(), Profile::Private.index());
        assert!(Profile::Private.is_private());
        assert!(!Profile::Normal.is_private());
    }
}
