//! Firefox 检测 + YouTube/Google 登录状态判断。
//! 隐私：只查询 cookie **是否存在且未过期**（`SELECT name, expiry`），从不读取 value；
//! 数据库先复制到临时目录再打开，用完即删。

use crate::error::{AppError, Result};
use crate::net::download::CancelToken;
use crate::proc::{hide_window, run_capture};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 任意一个存在且未过期，即认为已登录 Google/YouTube。
pub const LOGIN_COOKIES: &[&str] = &["SAPISID", "__Secure-3PSID", "__Secure-1PSID", "LOGIN_INFO", "SID"];
pub const LOGIN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F";
pub const YOUTUBE_REFRESH_URL: &str = "https://www.youtube.com/";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshMode {
    /// Firefox 原本未运行：最小化启动 -> 等待刷新 -> 优雅关闭刷盘
    MinimizedCycle,
    /// Firefox 原本已在运行：后台标签页刷新（不关闭用户浏览器）
    BackgroundTab,
}

pub async fn is_firefox_running() -> bool {
    let tasklist = Path::new("tasklist");
    match run_capture(
        tasklist,
        &["/FI".into(), "IMAGENAME eq firefox.exe".into(), "/NH".into()],
        &[],
        Duration::from_secs(5),
    )
    .await
    {
        Ok(o) => o.stdout.to_ascii_lowercase().contains("firefox.exe"),
        Err(_) => false,
    }
}

async fn sleep_cancellable(dur: Duration, cancel: &CancelToken) -> Result<()> {
    let start = std::time::Instant::now();
    while start.elapsed() < dur {
        if cancel.is_cancelled() {
            return Err(AppError::cancelled());
        }
        let rem = dur.saturating_sub(start.elapsed()).min(Duration::from_millis(200));
        tokio::time::sleep(rem).await;
    }
    Ok(())
}

/// 读取一条 Marionette 协议报文（`<byte_len>:<utf8_json>`）。
async fn mp_read<R: tokio::io::AsyncRead + Unpin>(r: &mut R) -> Result<String> {
    use tokio::io::AsyncReadExt;
    let mut len_str = String::with_capacity(8);
    let mut byte = [0u8; 1];
    loop {
        r.read_exact(&mut byte).await?;
        let ch = byte[0] as char;
        if ch == ':' {
            break;
        }
        if !ch.is_ascii_digit() || len_str.len() > 10 {
            return Err(AppError::new("marionette", "invalid Marionette frame header"));
        }
        len_str.push(ch);
    }
    let len: usize = len_str
        .parse()
        .map_err(|_| AppError::new("marionette", "invalid Marionette length"))?;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

async fn mp_call<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    s: &mut S,
    json: &str,
) -> Result<String> {
    use tokio::io::AsyncWriteExt;
    let header = format!("{}:", json.len());
    s.write_all(header.as_bytes()).await?;
    s.write_all(json.as_bytes()).await?;
    s.flush().await?;
    mp_read(s).await
}

/// 在 Firefox 完全退出后对 `cookies.sqlite` 执行 `PRAGMA wal_checkpoint(TRUNCATE)`，
/// 确保 `cookies.sqlite-wal` 全部合并进主库文件且清零（不读取任何表数据）。
fn checkpoint_cookies_wal(prof: &Path) {
    let db = prof.join("cookies.sqlite");
    if !db.is_file() {
        return;
    }
    if let Ok(conn) = rusqlite::Connection::open(&db) {
        let _ = conn.execute_batch("PRAGMA busy_timeout = 3000; PRAGMA wal_checkpoint(TRUNCATE);");
    }
}

/// 当 Firefox 未运行时：通过 Firefox 自带的 `--headless --marionette` 完全无窗口启动，
/// 精确等待 `youtube.com` 加载并刷新会话后，调用 `Marionette:Quit` 走应用内正常退出并自动刷盘。
async fn headless_marionette_refresh(
    exe: &Path,
    prof_dir: &Path,
    non_default: Option<&str>,
    wait: Duration,
    cancel: &CancelToken,
) -> Result<()> {
    let port_file = prof_dir.join("MarionetteActivePort");
    let _ = std::fs::remove_file(&port_file);

    let mut cmd = tokio::process::Command::new(exe);
    if let Some(p) = non_default {
        cmd.arg("-profile").arg(p);
    }
    cmd.args(["--headless", "--marionette"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    hide_window(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::new("spawn", format!("failed to start headless Firefox: {e}")))?;

    let mut port: Option<u16> = None;
    for _ in 0..40 {
        if cancel.is_cancelled() {
            let _ = child.kill().await;
            return Err(AppError::cancelled());
        }
        if let Ok(raw) = std::fs::read_to_string(&port_file) {
            if let Ok(p) = raw.trim().parse::<u16>() {
                port = Some(p);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let port = port.unwrap_or(2828);

    let session_res: Result<()> = async {
        let mut stream = tokio::time::timeout(
            Duration::from_secs(8),
            tokio::net::TcpStream::connect(("127.0.0.1", port)),
        )
        .await
        .map_err(|_| AppError::new("timeout", "Marionette connect timeout"))??;

        tokio::time::timeout(Duration::from_secs(10), mp_read(&mut stream))
            .await
            .map_err(|_| AppError::new("timeout", "Marionette greeting timeout"))??;

        tokio::time::timeout(
            Duration::from_secs(15),
            mp_call(&mut stream, r#"[0,1,"WebDriver:NewSession",{}]"#),
        )
        .await
        .map_err(|_| AppError::new("timeout", "Marionette NewSession timeout"))??;

        let nav = format!(r#"[0,2,"WebDriver:Navigate",{{"url":"{YOUTUBE_REFRESH_URL}"}}]"#);
        let _ = tokio::time::timeout(Duration::from_secs(30), mp_call(&mut stream, &nav)).await;

        // 页面 onload 后再留一小段时间让异步 RotateCookies 请求落盘
        let settle = wait.min(Duration::from_secs(6));
        let wait_res = sleep_cancellable(settle, cancel).await;

        let _ = tokio::time::timeout(
            Duration::from_secs(8),
            mp_call(&mut stream, r#"[0,3,"Marionette:Quit",{"flags":["eForceQuit"]}]"#),
        )
        .await;
        wait_res
    }
    .await;

    let _ = tokio::time::timeout(Duration::from_secs(15), child.wait()).await;
    let prof_owned = prof_dir.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || checkpoint_cookies_wal(&prof_owned)).await;
    session_res
}

/// 在每批下载开始前（或 Cookie 轮换失效时）通过 Firefox 重新打开一次 YouTube 以刷新会话 Cookie。
pub async fn refresh_youtube_cookies(
    selected_profile: Option<&str>,
    is_default_profile: bool,
    wait: Duration,
    cancel: &CancelToken,
) -> Result<RefreshMode> {
    let exe = find_firefox_exe().ok_or_else(|| AppError::new("no_firefox", "Firefox is not installed"))?;
    let non_default = selected_profile.filter(|_| !is_default_profile);

    if is_firefox_running().await {
        let mut cmd = tokio::process::Command::new(&exe);
        if let Some(p) = non_default {
            cmd.arg("-profile").arg(p);
        }
        cmd.arg("--url-background")
            .arg(YOUTUBE_REFRESH_URL)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        hide_window(&mut cmd);
        cmd.spawn()
            .map_err(|e| AppError::new("spawn", format!("failed to open Firefox background tab: {e}")))?;
        sleep_cancellable(wait, cancel).await?;
        Ok(RefreshMode::BackgroundTab)
    } else {
        let profiles = list_profiles();
        let prof_dir = pick_profile(selected_profile, &profiles)
            .ok_or_else(|| AppError::new("no_profile", "no Firefox profile found"))?;
        headless_marionette_refresh(&exe, Path::new(&prof_dir), non_default, wait, cancel).await?;
        Ok(RefreshMode::MinimizedCycle)
    }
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
