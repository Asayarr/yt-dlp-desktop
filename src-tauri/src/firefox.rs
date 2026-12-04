//! Firefox 检测 + YouTube/Google 登录状态判断。
//! 隐私：只查询 cookie **是否存在且未过期**（`SELECT name, expiry`），从不读取 value；
//! 数据库先复制到临时目录再打开，用完即删。

use crate::error::{AppError, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// 任意一个存在且未过期，即认为已登录 Google/YouTube。
pub const LOGIN_COOKIES: &[&str] = &["SAPISID", "__Secure-3PSID", "__Secure-1PSID", "LOGIN_INFO", "SID"];
pub const LOGIN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FirefoxProfile {
    pub name: String,
    pub path: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FirefoxStatus {
    pub installed: bool,
    pub exe: Option<String>,
    pub profiles: Vec<FirefoxProfile>,
    pub selected_profile: Option<String>,
    /// None = 无法判断（例如数据库被锁、没有 profile）
    pub logged_in: Option<bool>,
    pub error: Option<String>,
}

// ---------- 安装检测 ----------

#[cfg(windows)]
fn exe_from_registry() -> Option<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        if let Ok(k) = RegKey::predef(hive).open_subkey("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\firefox.exe") {
            if let Ok(v) = k.get_value::<String, _>("") {
                let p = PathBuf::from(v.trim_matches('"'));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn exe_from_registry() -> Option<PathBuf> {
    None
}

pub fn find_firefox_exe() -> Option<PathBuf> {
    if let Some(p) = exe_from_registry() {
        return Some(p);
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(var) {
            let p = PathBuf::from(base).join("Mozilla Firefox").join("firefox.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub fn firefox_root() -> Option<PathBuf> {
    std::env::var_os("YTDD_FIREFOX_ROOT")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Mozilla").join("Firefox")))
}

// ---------- profiles.ini ----------

/// 解析 profiles.ini。排序：安装默认 > `Default=1` 的 profile > 其余（保持文件顺序）。
pub fn parse_profiles_ini(text: &str, root: &Path) -> Vec<FirefoxProfile> {
    #[derive(Default)]
    struct Raw {
        name: String,
        path: String,
        relative: bool,
        default_flag: bool,
    }
    let mut raws: Vec<Raw> = Vec::new();
    let mut install_defaults: Vec<String> = Vec::new();
    let mut section = String::new();
    let mut cur: Option<Raw> = None;

    let flush = |cur: &mut Option<Raw>, raws: &mut Vec<Raw>| {
        if let Some(r) = cur.take() {
            if !r.path.is_empty() {
                raws.push(r);
            }
        }
    };

    for line in text.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            flush(&mut cur, &mut raws);
            section = line[1..line.len() - 1].to_string();
            if section.starts_with("Profile") {
                cur = Some(Raw { relative: true, ..Default::default() });
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if section.starts_with("Install") && k.eq_ignore_ascii_case("Default") {
            install_defaults.push(v.to_string());
        } else if let Some(r) = cur.as_mut() {
            match k.to_ascii_lowercase().as_str() {
                "name" => r.name = v.to_string(),
                "path" => r.path = v.to_string(),
                "isrelative" => r.relative = v == "1",
                "default" => r.default_flag = v == "1",
                _ => {}
            }
        }
    }
    flush(&mut cur, &mut raws);

    let norm = |s: &str| s.replace('\\', "/").to_ascii_lowercase();
    let mut profiles: Vec<(u8, usize, FirefoxProfile)> = raws
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let abs = if r.relative { root.join(r.path.replace('/', "\\")) } else { PathBuf::from(&r.path) };
            let is_install_default = install_defaults.iter().any(|d| norm(d) == norm(&r.path));
            let rank = if is_install_default { 0 } else if r.default_flag { 1 } else { 2 };
            (
                rank,
                i,
                FirefoxProfile {
                    name: if r.name.is_empty() { r.path.clone() } else { r.name },
                    path: abs.to_string_lossy().into_owned(),
                    is_default: rank < 2,
                },
            )
        })
        .collect();
    profiles.sort_by_key(|(rank, i, _)| (*rank, *i));
    // 只保留一个 is_default 标记（排序后的第一个）
    let mut out: Vec<FirefoxProfile> = profiles.into_iter().map(|(_, _, p)| p).collect();
    for (i, p) in out.iter_mut().enumerate() {
        p.is_default = i == 0 && p.is_default;
    }
    out
}

pub fn list_profiles() -> Vec<FirefoxProfile> {
    let Some(root) = firefox_root() else { return vec![] };
    let ini = root.join("profiles.ini");
    match std::fs::read_to_string(&ini) {
        Ok(t) => parse_profiles_ini(&t, &root),
        Err(_) => vec![],
    }
}

// ---------- 登录检测 ----------

/// 检查给定 profile 是否登录了 Google/YouTube。
pub fn check_login(profile: &Path) -> Result<bool> {
    let db = profile.join("cookies.sqlite");
    if !db.is_file() {
        return Err(AppError::new("no_cookie_db", format!("{} not found", db.display())));
    }
    let tmp = tempfile::tempdir()?;
    let copy = tmp.path().join("cookies.sqlite");
    std::fs::copy(&db, &copy).map_err(|e| {
        AppError::new("cookie_db_locked", format!("cannot read Firefox cookie database (close Firefox and retry): {e}"))
    })?;
    for ext in ["-wal", "-shm"] {
        let src = profile.join(format!("cookies.sqlite{ext}"));
        if src.is_file() {
            let _ = std::fs::copy(&src, tmp.path().join(format!("cookies.sqlite{ext}")));
        }
    }
    let conn = rusqlite::Connection::open(&copy)?;
    let placeholders = LOGIN_COOKIES.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    // 注意：只选 name 与 expiry，绝不选 value
    let sql = format!(
        "SELECT name, expiry FROM moz_cookies WHERE name IN ({placeholders}) \
         AND (host LIKE '%youtube.com' OR host LIKE '%google.com')"
    );
    let mut stmt = conn.prepare(&sql)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let rows = stmt.query_map(rusqlite::params_from_iter(LOGIN_COOKIES.iter()), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (_name, mut expiry) = row?;
        if expiry > 100_000_000_000 {
            expiry /= 1000; // 毫秒 -> 秒
        }
        if expiry == 0 || expiry > now {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 选择要使用的 profile：用户指定 > 默认 profile。
pub fn pick_profile(selected: Option<&str>, profiles: &[FirefoxProfile]) -> Option<String> {
    if let Some(s) = selected.filter(|s| !s.trim().is_empty()) {
        return Some(s.to_string());
    }
    profiles.first().map(|p| p.path.clone())
}

pub fn status(selected: Option<&str>) -> FirefoxStatus {
    let exe = find_firefox_exe();
    let profiles = list_profiles();
    let selected_profile = pick_profile(selected, &profiles);
    let (logged_in, error) = match &selected_profile {
        None => (None, Some("no_profile".to_string())),
        Some(p) => match check_login(Path::new(p)) {
            Ok(b) => (Some(b), None),
            Err(e) => (None, Some(e.code)),
        },
    };
    FirefoxStatus { installed: exe.is_some(), exe: exe.map(|p| p.to_string_lossy().into_owned()), profiles, selected_profile, logged_in, error }
}

/// 用 Firefox 打开 Google/YouTube 登录页。
pub fn open_login(selected_profile: Option<&str>, is_default_profile: bool) -> Result<()> {
    let exe = find_firefox_exe().ok_or_else(|| AppError::new("no_firefox", "Firefox is not installed"))?;
    let mut cmd = std::process::Command::new(exe);
    if let Some(p) = selected_profile {
        // 只有在用户明确选了“非默认” profile 时才指定，避免与正在运行的默认实例冲突
        if !is_default_profile {
            cmd.arg("-profile").arg(p);
        }
    }
    cmd.arg("-new-tab").arg(LOGIN_URL);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.spawn().map_err(|e| AppError::new("spawn", format!("failed to start Firefox: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const INI: &str = "\
[Install308046B0AF4A39CB]
Default=Profiles/xyz.default-release
Locked=1

[Profile1]
Name=dev-edition
IsRelative=1
Path=Profiles/abc.dev-edition

[Profile0]
Name=default-release
IsRelative=1
Path=Profiles/xyz.default-release
Default=1

[Profile2]
Name=abs
IsRelative=0
Path=D:\\ff\\abs

[General]
StartWithLastProfile=1
Version=2
";

    #[test]
    fn parses_and_orders_profiles() {
        let root = Path::new("C:\\Users\\u\\AppData\\Roaming\\Mozilla\\Firefox");
        let ps = parse_profiles_ini(INI, root);
        assert_eq!(ps.len(), 3);
        assert_eq!(ps[0].name, "default-release");
        assert!(ps[0].is_default);
        assert!(ps[0].path.ends_with("Profiles\\xyz.default-release"));
        assert!(ps[0].path.starts_with("C:\\Users\\u"));
        assert!(!ps[1].is_default && !ps[2].is_default);
        assert_eq!(ps[2].path, "D:\\ff\\abs");
    }

    #[test]
    fn empty_ini_has_no_profiles() {
        assert!(parse_profiles_ini("", Path::new("C:\\x")).is_empty());
    }

    #[test]
    fn legacy_default_flag_without_install_section() {
        let ini = "[Profile0]\nName=a\nIsRelative=1\nPath=Profiles/a\n\n[Profile1]\nName=b\nIsRelative=1\nPath=Profiles/b\nDefault=1\n";
        let ps = parse_profiles_ini(ini, Path::new("C:\\r"));
        assert_eq!(ps[0].name, "b");
        assert!(ps[0].is_default);
    }

    #[test]
    fn pick_profile_prefers_user_choice() {
        let ps = vec![FirefoxProfile { name: "d".into(), path: "P1".into(), is_default: true }];
        assert_eq!(pick_profile(Some("X"), &ps).as_deref(), Some("X"));
        assert_eq!(pick_profile(Some("  "), &ps).as_deref(), Some("P1"));
        assert_eq!(pick_profile(None, &[]), None);
    }

    fn make_profile(dir: &Path, cookies: &[(&str, &str, i64)]) {
        let conn = rusqlite::Connection::open(dir.join("cookies.sqlite")).unwrap();
        conn.execute(
            "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, host TEXT, name TEXT, value TEXT, expiry INTEGER)",
            [],
        )
        .unwrap();
        for (host, name, expiry) in cookies {
            conn.execute(
                "INSERT INTO moz_cookies (host, name, value, expiry) VALUES (?1, ?2, 'SECRET', ?3)",
                rusqlite::params![host, name, expiry],
            )
            .unwrap();
        }
    }

    const FAR: i64 = 4_102_444_800; // 2100-01-01

    #[test]
    fn detects_login_from_valid_cookie() {
        let d = tempfile::tempdir().unwrap();
        make_profile(d.path(), &[(".youtube.com", "SAPISID", FAR), (".example.com", "x", FAR)]);
        assert!(check_login(d.path()).unwrap());
    }

    #[test]
    fn expired_or_missing_cookies_mean_logged_out() {
        let d = tempfile::tempdir().unwrap();
        make_profile(d.path(), &[(".youtube.com", "SAPISID", 1_000_000_000), (".youtube.com", "PREF", FAR)]);
        assert!(!check_login(d.path()).unwrap());
    }

    #[test]
    fn session_cookie_counts_and_other_domain_does_not() {
        let d = tempfile::tempdir().unwrap();
        make_profile(d.path(), &[(".google.com", "__Secure-3PSID", 0)]);
        assert!(check_login(d.path()).unwrap());
        let d2 = tempfile::tempdir().unwrap();
        make_profile(d2.path(), &[(".evil.com", "SAPISID", FAR)]);
        assert!(!check_login(d2.path()).unwrap());
    }

    #[test]
    fn millisecond_expiry_is_handled() {
        let d = tempfile::tempdir().unwrap();
        make_profile(d.path(), &[(".youtube.com", "LOGIN_INFO", FAR * 1000)]);
        assert!(check_login(d.path()).unwrap());
    }

    #[test]
    fn missing_db_is_an_error_not_false() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(check_login(d.path()).unwrap_err().code, "no_cookie_db");
    }

    #[test]
    fn query_never_selects_value() {
        // 回归保护：源码中的 SQL 不得包含 value 列
        let src = include_str!("firefox.rs");
        let start = src.find("let sql = format!(").unwrap();
        let end = src[start..].find(");").unwrap() + start;
        assert!(!src[start..end].to_lowercase().contains("value"));
    }
}
