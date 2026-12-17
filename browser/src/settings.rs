//! Configurações do usuário, persistidas na tabela `settings` do SQLite.
//! Toda opção exposta na UI tem de passar por aqui (nada de estado só em memória
//! fingindo persistir).

use crate::storage::Store;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// "brave" (padrão) | "google" | "ddg" | "bing" | "custom" — barra de endereço.
    pub search_engine: String,
    /// Template do mecanismo personalizado, ex.: `https://duckduckgo.com/?q={query}`.
    /// Sem `{query}`, o termo é acrescentado codificado no fim da URL.
    pub search_custom_url: String,
    /// "" ou "start" = página inicial interna; senão URL http(s) aberta em nova aba.
    pub home_page: String,
    /// Pasta de downloads; vazio = pasta Downloads do usuário.
    pub download_dir: String,
    /// Máximo de WebViews vivas (suspensão LRU).
    pub max_alive_tabs: usize,
    /// Restaurar as abas da última sessão ao abrir.
    pub restore_session: bool,
    /// Tema da interface: "dark" (padrão) | "light" | "graphite".
    pub theme: String,
    /// Mostrar relógio/saudação na Home.
    pub home_show_clock: bool,
    /// Mostrar visitados recentemente na Home.
    pub home_show_recents: bool,
    /// Enviar cabeçalho "DNT: 1" nas requisições.
    pub dnt: bool,
    /// Bloquear cookies de terceiros.
    pub block_third_party_cookies: bool,
    /// Mostrar barra de favoritos abaixo da toolbar.
    pub show_bookmarks_bar: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine: "brave".to_string(),
            search_custom_url: String::new(),
            home_page: String::new(),
            download_dir: String::new(),
            max_alive_tabs: 6,
            // Padrão: abrir só a Home ao executar (restaurar sessão é opt-in nas Configurações).
            restore_session: false,
            theme: "dark".to_string(),
            home_show_clock: true,
            home_show_recents: true,
            dnt: false,
            block_third_party_cookies: false,
            show_bookmarks_bar: true,
        }
    }
}

impl Settings {
    pub fn load(store: &Store) -> Self {
        let mut s = Settings::default();
        if let Some(v) = store.get_setting("search_engine") {
            if matches!(v.as_str(), "brave" | "google" | "ddg" | "bing" | "custom") {
                s.search_engine = v;
            }
        }
        if let Some(v) = store.get_setting("search_custom_url") {
            s.search_custom_url = v;
        }
        if let Some(v) = store.get_setting("home_page") {
            s.home_page = v;
        }
        if let Some(v) = store.get_setting("download_dir") {
            s.download_dir = v;
        }
        if let Some(v) = store.get_setting("max_alive_tabs") {
            if let Ok(n) = v.parse::<usize>() {
                s.max_alive_tabs = n.clamp(2, 20);
            }
        }
        if let Some(v) = store.get_setting("restore_session") {
            s.restore_session = v == "1";
        }
        if let Some(v) = store.get_setting("theme") {
            if matches!(v.as_str(), "dark" | "light" | "graphite") {
                s.theme = v;
            }
        }
        if let Some(v) = store.get_setting("home_show_clock") {
            s.home_show_clock = v == "1";
        }
        if let Some(v) = store.get_setting("home_show_recents") {
            s.home_show_recents = v == "1";
        }
        if let Some(v) = store.get_setting("dnt") {
            s.dnt = v == "1";
        }
        if let Some(v) = store.get_setting("block_third_party_cookies") {
            s.block_third_party_cookies = v == "1";
        }
        if let Some(v) = store.get_setting("show_bookmarks_bar") {
            s.show_bookmarks_bar = v == "1";
        }
        s
    }

    pub fn save(&self, store: &Store) -> Result<(), String> {
        store.set_setting("search_engine", &self.search_engine)?;
        store.set_setting("search_custom_url", &self.search_custom_url)?;
        store.set_setting("home_page", &self.home_page)?;
        store.set_setting("download_dir", &self.download_dir)?;
        store.set_setting(
            "max_alive_tabs",
            &self.max_alive_tabs.clamp(2, 20).to_string(),
        )?;
        store.set_setting(
            "restore_session",
            if self.restore_session { "1" } else { "0" },
        )?;
        store.set_setting("theme", &self.theme)?;
        store.set_setting(
            "home_show_clock",
            if self.home_show_clock { "1" } else { "0" },
        )?;
        store.set_setting(
            "home_show_recents",
            if self.home_show_recents { "1" } else { "0" },
        )?;
        store.set_setting("dnt", if self.dnt { "1" } else { "0" })?;
        store.set_setting(
            "block_third_party_cookies",
            if self.block_third_party_cookies {
                "1"
            } else {
                "0"
            },
        )?;
        store.set_setting(
            "show_bookmarks_bar",
            if self.show_bookmarks_bar { "1" } else { "0" },
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_e_roundtrip() {
        let s = Store::open_in_memory();
        let padrao = Settings::load(&s);
        assert_eq!(padrao.search_engine, "brave");
        assert_eq!(padrao.max_alive_tabs, 6);
        assert!(!padrao.restore_session); // padrão: abrir só a Home

        let custom = Settings {
            search_engine: "custom".into(),
            search_custom_url: "https://duckduckgo.com/html/?q={query}".into(),
            home_page: "https://example.com".into(),
            download_dir: "D:\\\\Downloads".into(),
            max_alive_tabs: 3,
            restore_session: false,
            theme: "graphite".into(),
            home_show_clock: false,
            home_show_recents: true,
            dnt: true,
            block_third_party_cookies: true,
            show_bookmarks_bar: false,
        };
        custom.save(&s).unwrap();
        assert_eq!(Settings::load(&s), custom);
    }

    #[test]
    fn motor_invalido_cai_para_brave() {
        let s = Store::open_in_memory();
        s.set_setting("search_engine", "yahoo-inexistente").unwrap();
        assert_eq!(Settings::load(&s).search_engine, "brave");
    }
}
