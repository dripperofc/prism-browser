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

use crate::log;
use crate::profile::Profile;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub ts: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterListMeta {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub path: String,
    pub rule_count: usize,
    pub updated_ts: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermEntry {
    pub host: String,
    pub kind: String,
    pub allow: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadEntry {
    pub id: i64,
    pub url: String,
    pub path: String,
    pub filename: String,
    pub state: String,
    pub dangerous: bool,
    pub ts: i64,
    pub profile: String,
}

pub struct Store {
    conn: Mutex<Connection>,
    /// Decisões de permissão da sessão privada (host, kind, allow) — nunca vão ao disco.
    mem_perms: Mutex<Vec<(String, String, bool)>>,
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
    let l: Legacy =
        serde_json::from_str(texto).map_err(|e| format!("JSON legado inválido: {e}"))?;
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
        let store = Store {
            conn: Mutex::new(conn),
            mem_perms: Mutex::new(Vec::new()),
        };
        store.init_schema()?;
        Ok(store)
    }

    /// Fallback sem persistência (também usado nos testes).
    pub(crate) fn open_in_memory() -> Self {
        let conn = Connection::open_in_memory().expect("sqlite em memória");
        let s = Store {
            conn: Mutex::new(conn),
            mem_perms: Mutex::new(Vec::new()),
        };
        s.init_schema().expect("schema em memória");
        s
    }

    fn init_schema(&self) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        Self::migrate(&c)
    }

    /// Migrações versionadas via `PRAGMA user_version`.
    /// v1: history + bookmarks (formato que já existe em máquinas de usuário).
    /// v2: settings, permissions, downloads, sessions + bookmarks.folder.
    fn migrate(c: &Connection) -> Result<(), String> {
        let mut v: i64 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap_or(0);
        if v < 1 {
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
            .map_err(|e| format!("schema v1: {e}"))?;
            v = 1;
            c.pragma_update(None, "user_version", v)
                .map_err(|e| format!("gravar user_version: {e}"))?;
        }
        if v < 2 {
            c.execute_batch(
                "CREATE TABLE IF NOT EXISTS settings (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS permissions (
                     profile TEXT NOT NULL,
                     host TEXT NOT NULL,
                     kind TEXT NOT NULL,
                     allow INTEGER NOT NULL,
                     PRIMARY KEY (profile, host, kind)
                 );
                 CREATE TABLE IF NOT EXISTS downloads (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     profile TEXT NOT NULL,
                     url TEXT NOT NULL,
                     path TEXT NOT NULL,
                     filename TEXT NOT NULL,
                     state TEXT NOT NULL,
                     dangerous INTEGER NOT NULL DEFAULT 0,
                     ts INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS sessions (
                     profile TEXT PRIMARY KEY,
                     payload TEXT NOT NULL,
                     ts INTEGER NOT NULL
                 );",
            )
            .map_err(|e| format!("schema v2: {e}"))?;
            // bookmarks.folder (bancos v1 não têm a coluna)
            let tem_folder: bool = {
                let mut stmt = c
                    .prepare("PRAGMA table_info(bookmarks)")
                    .map_err(|e| e.to_string())?;
                let cols = stmt
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| e.to_string())?;
                let mut achou = false;
                for col in cols {
                    if col.map_err(|e| e.to_string())? == "folder" {
                        achou = true;
                    }
                }
                achou
            };
            if !tem_folder {
                c.execute(
                    "ALTER TABLE bookmarks ADD COLUMN folder TEXT NOT NULL DEFAULT ''",
                    [],
                )
                .map_err(|e| format!("alter bookmarks.folder: {e}"))?;
            }
            v = 2;
            c.pragma_update(None, "user_version", v)
                .map_err(|e| format!("gravar user_version: {e}"))?;
        }
        if v < 3 {
            c.execute_batch(
                "CREATE TABLE IF NOT EXISTS filter_lists (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     name TEXT NOT NULL,
                     url TEXT NOT NULL UNIQUE,
                     enabled INTEGER NOT NULL DEFAULT 1,
                     path TEXT NOT NULL,
                     rule_count INTEGER NOT NULL DEFAULT 0,
                     updated_ts INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE TABLE IF NOT EXISTS shields_exceptions (
                     host TEXT PRIMARY KEY,
                     ts INTEGER NOT NULL
                 );",
            )
            .map_err(|e| format!("schema v3: {e}"))?;
            v = 3;
            c.pragma_update(None, "user_version", v)
                .map_err(|e| format!("gravar user_version: {e}"))?;
        }
        Ok(())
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
            log(&format!(
                "migração JSON→SQLite: {n} registros importados de {}",
                cand.display()
            ));
            let dest = cand.with_extension("json.migrated");
            if let Err(e) = std::fs::rename(&cand, &dest) {
                log(&format!(
                    "migração: não renomeei o legado ({e}); ele será ignorado pela contagem"
                ));
            }
            return Ok(());
        }
        Ok(())
    }

    /// Importa entradas legadas como perfil normal. Retorna quantas entraram.
    pub fn import_legacy_entries(
        &self,
        history: &[Entry],
        bookmarks: &[Entry],
    ) -> Result<usize, String> {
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

    fn insert_history_unchecked(
        &self,
        profile: Profile,
        url: &str,
        title: &str,
    ) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT INTO history(profile,url,title,ts) VALUES(?1,?2,?3,?4)",
            params![profile.as_str(), url, title, agora_unix()],
        )
        .map_err(|e| format!("insert history: {e}"))?;
        Ok(())
    }

    fn insert_bookmark_unchecked(
        &self,
        profile: Profile,
        url: &str,
        title: &str,
    ) -> Result<(), String> {
        self.insert_bookmark_in(profile, url, title, "")
    }

    fn insert_bookmark_in(
        &self,
        profile: Profile,
        url: &str,
        title: &str,
        folder: &str,
    ) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT OR IGNORE INTO bookmarks(profile,url,title,folder) VALUES(?1,?2,?3,?4)",
            params![profile.as_str(), url, title, folder],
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
            .prepare(
                "SELECT url,title,ts FROM history WHERE profile='normal' ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| format!("preparar history: {e}"))?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(Entry {
                    url: r.get(0)?,
                    title: r.get(1)?,
                    folder: String::new(),
                    ts: r.get::<_, i64>(2).unwrap_or(0),
                })
            })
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
            .prepare(
                "SELECT url,title,folder FROM bookmarks WHERE profile='normal' ORDER BY folder,url",
            )
            .map_err(|e| format!("preparar bookmarks: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Entry {
                    url: r.get(0)?,
                    title: r.get(1)?,
                    folder: r.get(2)?,
                    ts: 0,
                })
            })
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

    pub fn delete_history_url(&self, profile: Profile, url: &str) -> Result<(), String> {
        if profile.is_private() {
            return Ok(());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "DELETE FROM history WHERE profile='normal' AND url=?1",
            params![url],
        )
        .map_err(|e| format!("apagar histórico: {e}"))?;
        Ok(())
    }

    // ---------- settings (chave/valor) ----------

    pub fn get_setting(&self, key: &str) -> Option<String> {
        let c = self.conn.lock().ok()?;
        c.query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .ok()?
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )
        .map_err(|e| format!("gravar setting {key}: {e}"))?;
        Ok(())
    }

    // ---------- permissões por site ----------

    pub fn permission_decision(&self, profile: Profile, host: &str, kind: &str) -> Option<bool> {
        if host.is_empty() {
            return None;
        }
        if profile.is_private() {
            return self.mem_perms.lock().ok().and_then(|v| {
                v.iter()
                    .find(|(h, k, _)| h == host && k == kind)
                    .map(|e| e.2)
            });
        }
        let c = self.conn.lock().ok()?;
        c.query_row(
            "SELECT allow FROM permissions WHERE profile='normal' AND host=?1 AND kind=?2",
            params![host, kind],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .ok()?
        .map(|v| v != 0)
    }

    pub fn set_permission(
        &self,
        profile: Profile,
        host: &str,
        kind: &str,
        allow: bool,
    ) -> Result<(), String> {
        if host.is_empty() {
            return Ok(());
        }
        if profile.is_private() {
            // Sessão privada: só em memória, some ao fechar o app.
            let mut v = self.mem_perms.lock().map_err(|e| e.to_string())?;
            v.retain(|(h, k, _)| !(h == host && k == kind));
            v.push((host.to_string(), kind.to_string(), allow));
            return Ok(());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT INTO permissions(profile,host,kind,allow) VALUES('normal',?1,?2,?3)
             ON CONFLICT(profile,host,kind) DO UPDATE SET allow=excluded.allow",
            params![host, kind, allow as i64],
        )
        .map_err(|e| format!("gravar permissão: {e}"))?;
        Ok(())
    }

    pub fn list_permissions(&self, profile: Profile) -> Result<Vec<PermEntry>, String> {
        if profile.is_private() {
            let v = self.mem_perms.lock().map_err(|e| e.to_string())?;
            return Ok(v
                .iter()
                .map(|(h, k, a)| PermEntry {
                    host: h.clone(),
                    kind: k.clone(),
                    allow: *a,
                })
                .collect());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = c
            .prepare(
                "SELECT host,kind,allow FROM permissions WHERE profile='normal' ORDER BY host,kind",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PermEntry {
                    host: r.get(0)?,
                    kind: r.get(1)?,
                    allow: r.get::<_, i64>(2)? != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn delete_permission(
        &self,
        profile: Profile,
        host: &str,
        kind: &str,
    ) -> Result<(), String> {
        if profile.is_private() {
            let mut v = self.mem_perms.lock().map_err(|e| e.to_string())?;
            v.retain(|(h, k, _)| !(h == host && k == kind));
            return Ok(());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "DELETE FROM permissions WHERE profile='normal' AND host=?1 AND kind=?2",
            params![host, kind],
        )
        .map_err(|e| format!("apagar permissão: {e}"))?;
        Ok(())
    }

    // ---------- downloads persistidos ----------

    pub fn record_download_start(
        &self,
        profile: Profile,
        url: &str,
        path: &str,
        filename: &str,
        dangerous: bool,
    ) -> Result<i64, String> {
        if profile.is_private() {
            return Ok(0);
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT INTO downloads(profile,url,path,filename,state,dangerous,ts) VALUES('normal',?1,?2,?3,'downloading',?4,?5)",
            params![url, path, filename, dangerous as i64, agora_unix()],
        )
        .map_err(|e| format!("inserir download: {e}"))?;
        Ok(c.last_insert_rowid())
    }

    pub fn complete_download(&self, id: i64, success: bool) -> Result<(), String> {
        if id <= 0 {
            return Ok(());
        }
        let state = if success { "completed" } else { "failed" };
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "UPDATE downloads SET state=?1 WHERE id=?2",
            params![state, id],
        )
        .map_err(|e| format!("concluir download: {e}"))?;
        Ok(())
    }

    pub fn list_downloads(&self, profile: Profile) -> Result<Vec<DownloadEntry>, String> {
        if profile.is_private() {
            return Ok(Vec::new());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = c
            .prepare("SELECT id,url,path,filename,state,dangerous,ts,profile FROM downloads WHERE profile='normal' ORDER BY id DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(DownloadEntry {
                    id: r.get(0)?,
                    url: r.get(1)?,
                    path: r.get(2)?,
                    filename: r.get(3)?,
                    state: r.get(4)?,
                    dangerous: r.get::<_, i64>(5)? != 0,
                    ts: r.get(6)?,
                    profile: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn delete_download(&self, profile: Profile, id: i64) -> Result<(), String> {
        if profile.is_private() {
            return Ok(());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "DELETE FROM downloads WHERE profile='normal' AND id=?1",
            params![id],
        )
        .map_err(|e| format!("apagar download: {e}"))?;
        Ok(())
    }

    // ---------- sessão (restauração) ----------

    pub fn save_session(&self, profile: Profile, payload_json: &str) -> Result<(), String> {
        if profile.is_private() {
            return Ok(());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT INTO sessions(profile,payload,ts) VALUES('normal',?1,?2)
             ON CONFLICT(profile) DO UPDATE SET payload=excluded.payload, ts=excluded.ts",
            params![payload_json, agora_unix()],
        )
        .map_err(|e| format!("salvar sessão: {e}"))?;
        Ok(())
    }

    pub fn load_session(&self, profile: Profile) -> Option<String> {
        if profile.is_private() {
            return None;
        }
        let c = self.conn.lock().ok()?;
        c.query_row(
            "SELECT payload FROM sessions WHERE profile='normal'",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()?
    }

    /// Alterna favorito (pasta raiz). Retorna o estado novo (true = favoritado).
    /// Privado: nunca grava, retorna false.
    pub fn toggle_bookmark(
        &self,
        profile: Profile,
        url: &str,
        title: &str,
    ) -> Result<bool, String> {
        self.toggle_bookmark_in(profile, url, title, "")
    }

    pub fn toggle_bookmark_in(
        &self,
        profile: Profile,
        url: &str,
        title: &str,
        folder: &str,
    ) -> Result<bool, String> {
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
            self.insert_bookmark_in(profile, url, title, folder)?;
            Ok(true)
        }
    }

    /// Importa favoritos (com pasta) ignorando duplicados. Retorna quantos entraram.
    pub fn import_bookmarks_entries(&self, entries: &[Entry]) -> Result<usize, String> {
        let mut n = 0;
        for e in entries {
            if eh_http(&e.url) && !self.is_bookmarked(Profile::Normal, &e.url) {
                self.insert_bookmark_in(Profile::Normal, &e.url, &e.title, &e.folder)?;
                n += 1;
            }
        }
        Ok(n)
    }

    // ---------- listas de filtros e exceções do Shields ----------

    pub fn upsert_filter_list(
        &self,
        name: &str,
        url: &str,
        path: &str,
        rule_count: usize,
    ) -> Result<i64, String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT INTO filter_lists(name,url,enabled,path,rule_count,updated_ts) VALUES(?1,?2,1,?3,?4,?5)
             ON CONFLICT(url) DO UPDATE SET name=excluded.name, path=excluded.path,
               rule_count=excluded.rule_count, updated_ts=excluded.updated_ts",
            params![name, url, path, rule_count as i64, agora_unix()],
        )
        .map_err(|e| format!("gravar lista de filtros: {e}"))?;
        let id: i64 = c
            .query_row(
                "SELECT id FROM filter_lists WHERE url=?1",
                params![url],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(id)
    }

    pub fn list_filter_lists(&self) -> Result<Vec<FilterListMeta>, String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = c
            .prepare(
                "SELECT id,name,url,enabled,path,rule_count,updated_ts FROM filter_lists ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(FilterListMeta {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    url: r.get(2)?,
                    enabled: r.get::<_, i64>(3)? != 0,
                    path: r.get(4)?,
                    rule_count: r.get::<_, i64>(5)? as usize,
                    updated_ts: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn set_filter_enabled(&self, id: i64, enabled: bool) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "UPDATE filter_lists SET enabled=?1 WHERE id=?2",
            params![enabled as i64, id],
        )
        .map_err(|e| format!("alternar lista: {e}"))?;
        Ok(())
    }

    pub fn delete_filter_list(&self, id: i64) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute("DELETE FROM filter_lists WHERE id=?1", params![id])
            .map_err(|e| format!("apagar lista: {e}"))?;
        Ok(())
    }

    pub fn shields_exceptions(&self) -> Result<Vec<String>, String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = c
            .prepare("SELECT host FROM shields_exceptions ORDER BY host")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn add_shields_exception(&self, host: &str) -> Result<(), String> {
        if host.is_empty() {
            return Ok(());
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "INSERT OR IGNORE INTO shields_exceptions(host,ts) VALUES(?1,?2)",
            params![host, agora_unix()],
        )
        .map_err(|e| format!("exceção shields: {e}"))?;
        Ok(())
    }

    pub fn remove_shields_exception(&self, host: &str) -> Result<(), String> {
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        c.execute(
            "DELETE FROM shields_exceptions WHERE host=?1",
            params![host],
        )
        .map_err(|e| format!("remover exceção: {e}"))?;
        Ok(())
    }

    /// (histórico, favoritos) do perfil normal — para logs/testes.
    pub fn count_profile(&self, profile: Profile) -> Result<(usize, usize), String> {
        if profile.is_private() {
            return Ok((0, 0));
        }
        let c = self.conn.lock().map_err(|e| e.to_string())?;
        let h: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM history WHERE profile='normal'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let b: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM bookmarks WHERE profile='normal'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok((h as usize, b as usize))
    }
}

// ---------- favoritos HTML (importar/exportar) ----------

fn escapar_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn desescapar_html(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Gera um arquivo de favoritos no formato Netscape (o que Chrome/Firefox/Edge exportam).
pub fn export_bookmarks_html(entries: &[Entry]) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<meta HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<title>Bookmarks</title>\n<h1>Bookmarks</h1>\n<DL><p>\n",
    );
    let mut pasta_atual = "";
    for e in entries {
        if e.folder != pasta_atual {
            if !pasta_atual.is_empty() {
                out.push_str("</DL><p>\n");
            }
            pasta_atual = &e.folder;
            if !pasta_atual.is_empty() {
                out.push_str(&format!(
                    "    <DT><h3>{}</h3>\n    <DL><p>\n",
                    escapar_html(pasta_atual)
                ));
            }
        }
        let titulo = if e.title.is_empty() {
            e.url.as_str()
        } else {
            e.title.as_str()
        };
        out.push_str(&format!(
            "    <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
            escapar_html(&e.url),
            agora_unix(),
            escapar_html(titulo)
        ));
    }
    if !pasta_atual.is_empty() {
        out.push_str("</DL><p>\n");
    }
    out.push_str("</DL><p>\n");
    out
}

/// Parser tolerante do formato Netscape: acompanha o último `<h3>` como pasta.
/// Não é um parser HTML completo — é suficiente para arquivos de favoritos reais.
pub fn import_bookmarks_html(texto: &str) -> Vec<Entry> {
    let lower = texto.to_ascii_lowercase();
    let mut out: Vec<Entry> = Vec::new();
    let mut pasta = String::new();
    let mut i = 0usize;
    let bytes = lower.as_bytes();
    while i < texto.len() {
        if lower[i..].starts_with("<h3") {
            if let Some(fim_tag) = lower[i..].find('>') {
                let ini = i + fim_tag + 1;
                if let Some(fim) = lower[ini..].find("</h3") {
                    pasta = desescapar_html(texto[ini..ini + fim].trim());
                }
            }
            i += 4;
            continue;
        }
        if lower[i..].starts_with("<a ") || lower[i..].starts_with("<a\t") {
            let janela_fim = (i + 2048).min(lower.len());
            let trecho = &lower[i..janela_fim];
            if let Some(href_pos) = trecho.find("href") {
                let resto = &trecho[href_pos + 4..];
                let resto = resto.trim_start_matches(['=', ' ', '\t']);
                let (url, depois_url) = if let Some(stripped) = resto.strip_prefix('"') {
                    match stripped.find('"') {
                        Some(f) => (&stripped[..f], i + (trecho.len() - stripped.len()) + f + 1),
                        None => continue,
                    }
                } else if let Some(stripped) = resto.strip_prefix('\'') {
                    match stripped.find('\'') {
                        Some(f) => (&stripped[..f], i + (trecho.len() - stripped.len()) + f + 1),
                        None => continue,
                    }
                } else if let Some(f) = resto.find(|c: char| c.is_whitespace() || c == '>') {
                    (&resto[..f], i + (trecho.len() - resto.len()) + f)
                } else {
                    continue;
                };
                let titulo = match lower[depois_url..].find('>') {
                    Some(gt) => {
                        let ini_t = depois_url + gt + 1;
                        match lower[ini_t..].find('<') {
                            Some(fim_t) => desescapar_html(texto[ini_t..ini_t + fim_t].trim()),
                            None => String::new(),
                        }
                    }
                    None => String::new(),
                };
                let url_limpo = desescapar_html(url.trim());
                if eh_http(&url_limpo) {
                    out.push(Entry {
                        url: url_limpo,
                        title: titulo,
                        folder: pasta.clone(),
                        ts: 0,
                    });
                }
                i = depois_url.max(i + 2);
                continue;
            }
        }
        i += 1;
        let _ = bytes;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historico_normal_grava_e_privado_nao() {
        let s = Store::open_in_memory();
        s.record_history(Profile::Normal, "https://a.com/", "A")
            .unwrap();
        s.record_history(Profile::Private, "https://segredo.com/", "S")
            .unwrap();
        s.record_history(Profile::Normal, "https://a.com/", "A")
            .unwrap(); // duplicado consecutivo

        let h = s.history(Profile::Normal, 10).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].url, "https://a.com/");
        assert!(s.history(Profile::Private, 10).unwrap().is_empty());
        assert_eq!(s.count_profile(Profile::Normal).unwrap(), (1, 0));
    }

    #[test]
    fn favorito_privado_nunca_persiste() {
        let s = Store::open_in_memory();
        assert!(!s
            .toggle_bookmark(Profile::Private, "https://x.com/", "X")
            .unwrap());
        assert!(s.bookmarks(Profile::Private).unwrap().is_empty());
        assert!(s.bookmarks(Profile::Normal).unwrap().is_empty());

        assert!(s
            .toggle_bookmark(Profile::Normal, "https://x.com/", "X")
            .unwrap());
        assert!(s.is_bookmarked(Profile::Normal, "https://x.com/"));
        assert!(!s
            .toggle_bookmark(Profile::Normal, "https://x.com/", "X")
            .unwrap());
        assert!(!s.is_bookmarked(Profile::Normal, "https://x.com/"));
    }

    #[test]
    fn limpar_historico_so_normal() {
        let s = Store::open_in_memory();
        s.record_history(Profile::Normal, "https://a.com/", "")
            .unwrap();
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
        let h = s.history(Profile::Normal, 5).unwrap();
        assert_eq!(h[0].url, "https://old.com/");
        assert_eq!(h[0].title, "Old");
        assert_eq!(h[0].folder, "");
        assert!(h[0].ts > 0);
    }

    #[test]
    fn downloads_e_permissoes_respeitam_perfil() {
        let s = Store::open_in_memory();
        // privado: downloads não persistem; permissão fica só na sessão (memória)
        assert_eq!(
            s.record_download_start(
                Profile::Private,
                "https://x.com/f.zip",
                "C:\\f.zip",
                "f.zip",
                false
            )
            .unwrap(),
            0
        );
        s.set_permission(Profile::Private, "x.com", "camera", true)
            .unwrap();
        assert_eq!(
            s.permission_decision(Profile::Private, "x.com", "camera"),
            Some(true)
        );
        assert_eq!(s.list_permissions(Profile::Private).unwrap().len(), 1);
        assert!(s.list_downloads(Profile::Private).unwrap().is_empty());

        // normal: persiste e conclui
        let id = s
            .record_download_start(
                Profile::Normal,
                "https://x.com/f.zip",
                "C:\\f.zip",
                "f.zip",
                true,
            )
            .unwrap();
        assert!(id > 0);
        s.complete_download(id, true).unwrap();
        let d = s.list_downloads(Profile::Normal).unwrap();
        assert_eq!(d[0].state, "completed");
        assert!(d[0].dangerous);
        s.delete_download(Profile::Normal, id).unwrap();
        assert!(s.list_downloads(Profile::Normal).unwrap().is_empty());

        s.set_permission(Profile::Normal, "x.com", "camera", true)
            .unwrap();
        assert_eq!(
            s.permission_decision(Profile::Normal, "x.com", "camera"),
            Some(true)
        );
        assert_eq!(s.list_permissions(Profile::Normal).unwrap().len(), 1);
        s.delete_permission(Profile::Normal, "x.com", "camera")
            .unwrap();
        assert_eq!(
            s.permission_decision(Profile::Normal, "x.com", "camera"),
            None
        );
    }

    #[test]
    fn favoritos_com_pasta_e_sessao() {
        let s = Store::open_in_memory();
        s.toggle_bookmark_in(Profile::Normal, "https://p.com/", "P", "Trabalho")
            .unwrap();
        let b = s.bookmarks(Profile::Normal).unwrap();
        assert_eq!(b[0].folder, "Trabalho");
        s.save_session(Profile::Normal, "[{\"url\":\"https://p.com/\"}]")
            .unwrap();
        assert!(s.load_session(Profile::Normal).unwrap().contains("p.com"));
        s.save_session(Profile::Private, "x").unwrap();
        assert_eq!(s.load_session(Profile::Private), None);
    }

    #[test]
    fn html_favoritos_roundtrip() {
        let entradas = vec![
            Entry {
                url: "https://a.com/?x=1&y=2".into(),
                title: "A <B>".into(),
                folder: String::new(),
                ts: 0,
            },
            Entry {
                url: "https://b.com/".into(),
                title: "Bee".into(),
                folder: "Trabalho".into(),
                ts: 0,
            },
        ];
        let html = export_bookmarks_html(&entradas);
        let de_volta = import_bookmarks_html(&html);
        assert_eq!(de_volta.len(), 2, "html: {html}");
        assert_eq!(de_volta[0].url, "https://a.com/?x=1&y=2");
        assert_eq!(de_volta[0].title, "A <B>");
        assert_eq!(de_volta[1].folder, "Trabalho");
    }

    #[test]
    fn migra_banco_v1_para_v2_preservando_dados() {
        let dir = std::env::temp_dir().join(format!("prism-mig-{}", std::process::id()));
        let db = dir.join("v1.db");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "CREATE TABLE history (id INTEGER PRIMARY KEY AUTOINCREMENT, profile TEXT NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', ts INTEGER NOT NULL);
                 CREATE TABLE bookmarks (profile TEXT NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', PRIMARY KEY (profile, url));
                 INSERT INTO history(profile,url,title,ts) VALUES('normal','https://velho.com/','V',1);",
            )
            .unwrap();
        }
        let s = Store::open_path(&db).unwrap();
        assert_eq!(
            s.history(Profile::Normal, 5).unwrap()[0].url,
            "https://velho.com/"
        );
        {
            let c = s.conn.lock().unwrap();
            let v: i64 = c
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap();
            assert_eq!(v, 3);
        }
        s.toggle_bookmark_in(Profile::Normal, "https://novo.com/", "N", "Pasta")
            .unwrap();
        assert_eq!(s.bookmarks(Profile::Normal).unwrap()[0].folder, "Pasta");

        // v3: listas e exceções do Shields persistem sobre o banco migrado
        let id = s
            .upsert_filter_list(
                "EasyList",
                "https://easylist.to/easylist/easylist.txt",
                "C:\\listas\\easy.txt",
                123,
            )
            .unwrap();
        assert!(id > 0);
        assert_eq!(s.list_filter_lists().unwrap()[0].rule_count, 123);
        s.add_shields_exception("ex.com").unwrap();
        assert_eq!(s.shields_exceptions().unwrap(), vec!["ex.com".to_string()]);
        s.remove_shields_exception("ex.com").unwrap();
        assert!(s.shields_exceptions().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persiste_apos_reabrir() {
        let dir = std::env::temp_dir().join(format!("prism-test-{}", std::process::id()));
        let db = dir.join("t.db");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let s = Store::open_path(&db).unwrap();
            s.record_history(Profile::Normal, "https://keep.com/", "K")
                .unwrap();
            s.toggle_bookmark(Profile::Normal, "https://keep.com/", "K")
                .unwrap();
        }
        {
            let s = Store::open_path(&db).unwrap();
            assert_eq!(s.count_profile(Profile::Normal).unwrap(), (1, 1));
            assert_eq!(
                s.history(Profile::Normal, 5).unwrap()[0].url,
                "https://keep.com/"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
