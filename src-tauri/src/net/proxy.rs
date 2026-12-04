use crate::config::{ProxyConfig, ProxyMode};
use crate::error::Result;
use std::time::Duration;

/// 解析 Windows「Internet 选项」里的 ProxyServer 字符串。
/// 支持：`127.0.0.1:7890`、`http=a:1;https=b:2;socks=c:3`。返回带 scheme 的代理 URL。
pub fn parse_wininet_proxy(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if !raw.contains('=') {
        return Some(normalize_proxy_url(raw));
    }
    let mut http = None;
    let mut https = None;
    let mut socks = None;
    for part in raw.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            match k.trim().to_ascii_lowercase().as_str() {
                "https" => https = Some(v.to_string()),
                "http" => http = Some(v.to_string()),
                "socks" => socks = Some(v.to_string()),
                _ => {}
            }
        }
    }
    if let Some(v) = https.or(http) {
        return Some(normalize_proxy_url(&v));
    }
    socks.map(|v| {
        if v.contains("://") {
            v
        } else {
            format!("socks5://{v}")
        }
    })
}

fn normalize_proxy_url(s: &str) -> String {
    if s.contains("://") {
        s.to_string()
    } else {
        format!("http://{s}")
    }
}

#[cfg(windows)]
fn system_proxy_from_registry() -> Option<String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .ok()?;
    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").ok()?;
    parse_wininet_proxy(&server)
}

#[cfg(not(windows))]
fn system_proxy_from_registry() -> Option<String> {
    None
}

fn system_proxy_from_env() -> Option<String> {
    for k in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "HTTP_PROXY", "http_proxy"] {
        if let Ok(v) = std::env::var(k) {
            if !v.trim().is_empty() {
                return Some(normalize_proxy_url(v.trim()));
            }
        }
    }
    None
}

/// 计算生效的代理 URL。同一个值既给 App 自身下载使用，也传给 yt-dlp 的 `--proxy`。
pub fn effective_proxy_url(cfg: &ProxyConfig) -> Option<String> {
    match cfg.mode {
        ProxyMode::None => None,
        ProxyMode::Custom => {
            let u = cfg.url.trim();
            if u.is_empty() {
                None
            } else {
                Some(normalize_proxy_url(u))
            }
        }
        ProxyMode::System => system_proxy_from_registry().or_else(system_proxy_from_env),
    }
}

/// 构建 HTTP 客户端：显式代理（不依赖 reqwest 自带的系统代理探测，行为可预期）。
pub fn build_client(cfg: &ProxyConfig) -> Result<reqwest::Client> {
    let mut b = reqwest::Client::builder()
        .user_agent(concat!("yt-dlp-desktop/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .no_proxy();
    if let Some(url) = effective_proxy_url(cfg) {
        b = b.proxy(reqwest::Proxy::all(&url).map_err(|e| {
            crate::error::AppError::new("bad_proxy", format!("invalid proxy '{url}': {e}"))
        })?);
    }
    Ok(b.build()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_host_port() {
        assert_eq!(parse_wininet_proxy("127.0.0.1:16895").as_deref(), Some("http://127.0.0.1:16895"));
    }

    #[test]
    fn per_protocol_prefers_https_then_http() {
        assert_eq!(
            parse_wininet_proxy("http=a:1;https=b:2;socks=c:3").as_deref(),
            Some("http://b:2")
        );
        assert_eq!(parse_wininet_proxy("http=a:1;socks=c:3").as_deref(), Some("http://a:1"));
    }

    #[test]
    fn socks_only() {
        assert_eq!(parse_wininet_proxy("socks=c:3").as_deref(), Some("socks5://c:3"));
    }

    #[test]
    fn empty_is_none() {
        assert_eq!(parse_wininet_proxy("  "), None);
        assert_eq!(parse_wininet_proxy("http="), None);
    }

    #[test]
    fn modes() {
        let none = ProxyConfig { mode: ProxyMode::None, url: "http://x:1".into() };
        assert_eq!(effective_proxy_url(&none), None);
        let custom = ProxyConfig { mode: ProxyMode::Custom, url: "127.0.0.1:7890".into() };
        assert_eq!(effective_proxy_url(&custom).as_deref(), Some("http://127.0.0.1:7890"));
        let socks = ProxyConfig { mode: ProxyMode::Custom, url: "socks5://127.0.0.1:1080".into() };
        assert_eq!(effective_proxy_url(&socks).as_deref(), Some("socks5://127.0.0.1:1080"));
        let empty = ProxyConfig { mode: ProxyMode::Custom, url: " ".into() };
        assert_eq!(effective_proxy_url(&empty), None);
    }

    #[test]
    fn builds_clients() {
        assert!(build_client(&ProxyConfig { mode: ProxyMode::None, url: String::new() }).is_ok());
        assert!(build_client(&ProxyConfig { mode: ProxyMode::Custom, url: "socks5://127.0.0.1:1080".into() }).is_ok());
    }
}
