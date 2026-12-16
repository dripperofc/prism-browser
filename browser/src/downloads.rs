//! Lógica pura do gerenciador de downloads: nome do arquivo a partir da URL,
//! caminho único (sem sobrescrever) e classificação de risco por extensão.
//! O estado (começou/concluiu/falhou) é registrado pela camada WebView via handlers.

use std::path::{Path, PathBuf};

/// Extensões tratadas como potencialmente perigosas na UI (aviso, não bloqueio).
const PERIGOSAS: &[&str] = &[
    "exe", "msi", "bat", "cmd", "ps1", "scr", "com", "jar", "dll", "vbs", "js", "jse", "wsf",
    "hta", "lnk", "reg", "rpm", "deb", "dmg", "pkg", "appimage",
];

pub fn is_dangerous(filename: &str) -> bool {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    !ext.is_empty() && ext != filename.to_ascii_lowercase() && PERIGOSAS.contains(&ext.as_str())
}

/// Nome de arquivo para uma URL de download. Cai para `download` se a URL não tiver nome.
/// Nunca confia no nome cru: decodifica **e descarta qualquer componente de caminho**
/// (`%2e%2e%2fsegredo` vira `segredo`, `a/b/c.txt` vira `c.txt`) — sem path traversal.
pub fn filename_from_url(url: &str) -> String {
    let sem_query = url.split(['?', '#']).next().unwrap_or(url);
    let ultimo = sem_query.rsplit('/').next().unwrap_or("");
    let dec = percent_decode(ultimo);
    let dec = dec.rsplit(['/', '\\']).next().unwrap_or("").to_string();
    let limpo: String = dec
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let limpo = limpo.trim().trim_matches('.');
    if limpo.is_empty() {
        "download".to_string()
    } else {
        limpo.to_string()
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(n) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Primeiro caminho livre em `dir` para `filename`: `nome.ext`, `nome (1).ext`, …
pub fn unique_path(dir: &Path, filename: &str) -> PathBuf {
    let inicial = dir.join(filename);
    if !inicial.exists() {
        return inicial;
    }
    let (base, ext) = match filename.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b.to_string(), format!(".{e}")),
        _ => (filename.to_string(), String::new()),
    };
    for n in 1..1000 {
        let cand = dir.join(format!("{base} ({n}){ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    inicial
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nome_e_perigo() {
        assert_eq!(filename_from_url("https://x.com/a/b.zip?token=1"), "b.zip");
        assert_eq!(
            filename_from_url("https://x.com/a/meu%20arquivo.pdf"),
            "meu arquivo.pdf"
        );
        assert_eq!(filename_from_url("https://x.com/"), "download");
        assert!(is_dangerous("setup.exe"));
        assert!(is_dangerous("x.MSI"));
        assert!(!is_dangerous("foto.png"));
        assert!(!is_dangerous("sem-extensao"));
    }

    #[test]
    fn nome_nao_escapa_da_pasta() {
        // traversal via percent-encoding e separadores crus
        assert_eq!(
            filename_from_url("https://x.com/%2e%2e%2fsegredo.txt"),
            "segredo.txt"
        );
        assert_eq!(
            filename_from_url("https://x.com/a/../../etc/passwd"),
            "passwd"
        );
        assert_eq!(
            filename_from_url("https://x.com/..%5c..%5cevil.exe"),
            "evil.exe"
        );
        assert_eq!(filename_from_url("https://x.com/%2e%2e%2f"), "download");
        let dir = std::path::Path::new("C:\\pasta");
        let p = unique_path(
            dir,
            &filename_from_url("https://x.com/%2e%2e%2fsegredo.txt"),
        );
        assert!(p.starts_with(dir));
    }

    #[test]
    fn caminho_unico_nao_sobrescreve() {
        let dir = std::env::temp_dir().join(format!("prism-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "a.txt"), dir.join("a (1).txt"));
        assert_eq!(unique_path(&dir, "b.txt"), dir.join("b.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
