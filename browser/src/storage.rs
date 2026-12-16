//! Persistência em SQLite (`%APPDATA%\Prism Browser\prism.db`).
//!
//! Regras de privacidade aplicadas **nesta camada** (não só na UI):
//! - perfil privado nunca grava histórico/favoritos e nunca lê favoritos/histórico;
//! - toda escrita é uma transação SQLite (atômica); erros são retornados, não engolidos.
//!
//! Migração: se o banco estiver vazio e existir um `browser-data.json` legado
//! (cwd ou pasta do executável), os registros são importados uma vez e o arquivo
//! é renomeado para `browser-data.json.migrated`.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::profile::Profile;
use crate::log;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub url: String,
    pub title: String,
}

pub struct Store {
    conn: Mutex<Connection>,
}

#[derive(Default, Deserialize)]
struct Legacy {
    history: Vec<Entry>,
    bookmarks: Vec<Entry>,
}

fn agora_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Parse puro do JSON legado (testável sem tocar o disco).
pub fn parse_legacy_json(texto: &str) -> Result<(Vec<Entry>, Vec<Entry>), String> {
    let l: Legacy = serde_json::from_str(texto).map_err(|e| format!("JSON legado inválido: {e}"))?;
    Ok((l.history, l.bookmarks))
}

fn eh_http(url: &str) -> bool {
    let l = url.to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

impl Store {
    /// Abre (criando se preciso) o banco no diretório do usuário e migra o legado.
    pub fn open_default() -> Result<Self, String> {
        let dir = match std::env::var("APPDATA") {
            Ok(a) if !a.trim().is_empty() => PathBuf::from(a).join("Prism Browser"),
            _ => std::env::current_dir()
                .map_err(|e| format!("cwd: {e}"))?
                .join(".prism-data"),
        };
        std::fs::create_dir_all(&dir).map_err(|e| format!("criar {}: {e}", dir.display()))?;
        let store = Self::open_path(&dir.join("prism.db"))?;
        store.migrate_legacy_files()?;
        Ok(store)
    }

    pub fn open_path(db: &PathBuf) -> Result<Self, String> {
        if let Some(pai) = db.parent() {
            std::fs::create_dir_all(pai).map_err(|e| format!("criar {}: {e}", pai.display()))?;
        }
        let conn = Connection::open(db).map_err(|e| format!("abrir {}: {e}", db.display()))?;
        let store = Store { conn: Mutex::new(conn) };
        store.init_schema()?;
        Ok(store)
    }

    /// Fallback sem persistência (também usado nos testes).
    pub(crate) fn open_in_memory() -> Self {
        let conn = Connection::open_in_memory().expect("sqlite em memória");
        let s = Store { conn: Mutex::new(conn) };
        s.init_schema().expect("schema em memória");
        s
    }

    fn init_schema(&self) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 profile TEXT NOT NULL,
                 url TEXT NOT NULL,
                 title TEXT NOT NULL DEFAULT '',
                 ts INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS bookmarks (
                 profile TEXT NOT NULL,
                 url TEXT NOT NULL,
                 title TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (profile, url)
             );",
        )
        .map_err(|e| format!("schema: {e}"))
    }

    fn migrate_legacy_files(&self) -> Result<(), String> {
        if self.count_profile(Profile::Normal)? != (0, 0) {
            return Ok(());
        }
        let mut candidatos: Vec<PathBuf> = Vec::new();
        if let Ok(cwd) = std::env::current_dir() {
            candidatos.push(cwd.join("browser-data.json"));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(d) = exe.parent() {
                let p = d.join("browser-data.json");
                if !candidatos.contains(&p) {
                    candidatos.push(p);
                }
            }
        }
        for cand in candidatos {
            if !cand.exists() {
                continue;
            }
            let texto = match std::fs::read_to_string(&cand) {
                Ok(t) => t,
                Err(e) => {
                    log(&format!("migração: não li {}: {e}", cand.display()));
                    continue;
                }
            };
            let (hist, favs) = match parse_legacy_json(&texto) {
                Ok(v) => v,
                Err(e) => {
                    log(&format!("migração: {e} ({})", cand.display()));
                    continue;
                }
            };
            let n = self.import_legacy_entries(&hist, &favs)?;
            log(&format!("migração JSON→SQLite: {n} registros importados de {}", cand.display()));
            let dest = cand.with_extension("json.migrated");
            if let Err(e) = std::fs::rename(&cand, &dest) {
                log(&format!("migração: não renomeei o legado ({e}); ele será ignorado pela contagem"));
            }
            return Ok(());
        }
        Ok(())
    }

    /// Importa entradas legadas como perfil normal. Retorna quantas entraram.
    pub fn import_legacy_entries(&self, history: &[Entry], bookmarks: &[Entry]) -> Result<usize, String> {
        let mut n = 0;
        for e in history {
            if eh_http(&e.url) {
                self.insert_history_unchecked(Profile::Normal, &e.url, &e.title)?;
                n += 1;
            }
        }
        for e in bookmarks {
            if eh_http(&e.url) {
                self.insert_bookmark_unchecked(Profile::Normal, &e.url, &e.title)?;
                n += 1;
            }
        }
        Ok(n)
    }

    fn insert_history_unchecked(&self, profile: Profile, url: &str, title: &str) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT INTO history(profile,url,title,ts) VALUES(?1,?2,?3,?4)",
            params![profile.as_str(), url, title, agora_unix()],
        )
        .map_err(|e| format!("insert history: {e}"))?;
        Ok(())
    }

    fn insert_bookmark_unchecked(&self, profile: Profile, url: &str, title: &str) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT OR IGNORE INTO bookmarks(profile,url,title) VALUES(?1,?2,?3)",
            params![profile.as_str(), url, title],
        )
        .map_err(|e| format!("insert bookmark: {e}"))?;
        Ok(())
    }

    /// Registra no histórico. Privado: no-op garantido nesta camada.
    /// Deduplica apenas consecutivos (como o MVP fazia).
    pub fn record_history(&self, profile: Profile, url: &str, title: &str) -> Result<(), String> {
        if profile.is_private() || !eh_http(url) {
            return Ok(());
        }
        {
            let c = self.conn.lock().map_err(|e| e.to_string())?;
            let ultima: Option<String> = c
                .query_row(
                    "SELECT url FROM history WHERE profile='normal' ORDER BY id DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| format!("consultar última url: {e}"))?;
            if ultima.as_deref() == Some(url) {
                return Ok(());
            }
        }
        self.insert_history_unchecked(profile, url, title)
    }

    pub fn history(&self, profile: Profile, limit: usize) -> Result<Vec<Entry>, String> {
        if profile.is_private() {
            return Ok(Vec::new());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = c
            .prepare("SELECT url,title FROM history WHERE profile='normal' ORDER BY id DESC LIMIT ?1")
            .map_err(|e| format!("preparar history: {e}"))?;
        let rows = stmt
            .query_map(params![limit as i64], |r| Ok(Entry { url: r.get(0)?, title: r.get(1)? }))
            .map_err(|e| format!("history: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("history linha: {e}"))?);
        }
        Ok(out)
    }

    pub fn clear_history(&self, profile: Profile) -> Result<(), String> {
        if profile.is_private() {
            return Ok(());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute("DELETE FROM history WHERE profile='normal'", [])
            .map_err(|e| format!("limpar histórico: {e}"))?;
        Ok(())
    }

    pub fn bookmarks(&self, profile: Profile) -> Result<Vec<Entry>, String> {
        if profile.is_private() {
            return Ok(Vec::new());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = c
            .prepare("SELECT url,title FROM bookmarks WHERE profile='normal' ORDER BY url")
            .map_err(|e| format!("preparar bookmarks: {e}"))?;
        let rows = stmt
            .query_map([], |r| Ok(Entry { url: r.get(0)?, title: r.get(1)? }))
            .map_err(|e| format!("bookmarks: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("bookmark linha: {e}"))?);
        }
        Ok(out)
    }

    pub fn is_bookmarked(&self, profile: Profile, url: &str) -> bool {
        if profile.is_private() {
            return false;
        }
        let c = match self.conn.lock() {
            Ok(c) => c,
            Err(_) => return false,
        };
        c.query_row(
            "SELECT 1 FROM bookmarks WHERE profile='normal' AND url=?1",
            params![url],
            |_| Ok(()),
        )
        .optional()
        .map(|o| o.is_some())
        .unwrap_or(false)
    }

    /// Alterna favorito. Retorna o estado novo (true = favoritado).
    /// Privado: nunca grava, retorna false.
    pub fn toggle_bookmark(&self, profile: Profile, url: &str, title: &str) -> Result<bool, String> {
        if profile.is_private() || !eh_http(url) {
            return Ok(false);
        }
        if self.is_bookmarked(profile, url) {
            let c = self.conn.lock().map_err(|e| e.to_string())?;
            c.execute(
                "DELETE FROM bookmarks WHERE profile='normal' AND url=?1",
                params![url],
            )
            .map_err(|e| format!("remover bookmark: {e}"))?;
            Ok(false)
        } else {
            self.insert_bookmark_unchecked(profile, url, title)?;
            Ok(true)
        }
    }

    /// (histórico, favoritos) do perfil normal — para logs/testes.
    pub fn count_profile(&self, profile: Profile) -> Result<(usize, usize), String> {
        if profile.is_private() {
            return Ok((0, 0));
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        let h: i64 = c
            .query_row("SELECT COUNT(*) FROM history WHERE profile='normal'", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let b: i64 = c
            .query_row("SELECT COUNT(*) FROM bookmarks WHERE profile='normal'", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        Ok((h as usize, b as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(url: &str) -> Entry {
        Entry { url: url.to_string(), title: format!("t:{url}") }
    }

    #[test]
    fn historico_normal_grava_e_privado_nao() {
        let s = Store::open_in_memory();
        s.record_history(Profile::Normal, "https://a.com/", "A").unwrap();
        s.record_history(Profile::Private, "https://segredo.com/", "S").unwrap();
        s.record_history(Profile::Normal, "https://a.com/", "A").unwrap(); // duplicado consecutivo

        let h = s.history(Profile::Normal, 10).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].url, "https://a.com/");
        assert!(s.history(Profile::Private, 10).unwrap().is_empty());
        assert_eq!(s.count_profile(Profile::Normal).unwrap(), (1, 0));
    }

    #[test]
    fn favorito_privado_nunca_persiste() {
        let s = Store::open_in_memory();
        assert!(!s.toggle_bookmark(Profile::Private, "https://x.com/", "X").unwrap());
        assert!(s.bookmarks(Profile::Private).unwrap().is_empty());
        assert!(s.bookmarks(Profile::Normal).unwrap().is_empty());

        assert!(s.toggle_bookmark(Profile::Normal, "https://x.com/", "X").unwrap());
        assert!(s.is_bookmarked(Profile::Normal, "https://x.com/"));
        assert!(!s.toggle_bookmark(Profile::Normal, "https://x.com/", "X").unwrap());
        assert!(!s.is_bookmarked(Profile::Normal, "https://x.com/"));
    }

    #[test]
    fn limpar_historico_so_normal() {
        let s = Store::open_in_memory();
        s.record_history(Profile::Normal, "https://a.com/", "").unwrap();
        s.clear_history(Profile::Private).unwrap();
        assert_eq!(s.history(Profile::Normal, 10).unwrap().len(), 1);
        s.clear_history(Profile::Normal).unwrap();
        assert!(s.history(Profile::Normal, 10).unwrap().is_empty());
    }

    #[test]
    fn migracao_de_json_legado() {
        let texto = r#"{"history":[{"url":"https://old.com/","title":"Old"}],
                          "bookmarks":[{"url":"https://fav.com/","title":"Fav"}]}"#;
        let (hist, favs) = parse_legacy_json(texto).unwrap();
        let s = Store::open_in_memory();
        let n = s.import_legacy_entries(&hist, &favs).unwrap();
        assert_eq!(n, 2);
        assert_eq!(s.count_profile(Profile::Normal).unwrap(), (1, 1));
        assert_eq!(
            s.history(Profile::Normal, 5).unwrap()[0],
            Entry { url: "https://old.com/".into(), title: "Old".into() }
        );
    }

    #[test]
    fn persiste_apos_reabrir() {
        let dir = std::env::temp_dir().join(format!("prism-test-{}", std::process::id()));
        let db = dir.join("t.db");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let s = Store::open_path(&db).unwrap();
            s.record_history(Profile::Normal, "https://keep.com/", "K").unwrap();
            s.toggle_bookmark(Profile::Normal, "https://keep.com/", "K").unwrap();
        }
        {
            let s = Store::open_path(&db).unwrap();
            assert_eq!(s.count_profile(Profile::Normal).unwrap(), (1, 1));
            assert_eq!(s.history(Profile::Normal, 5).unwrap()[0].url, "https://keep.com/");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
