use crate::error::Result;
use crate::paths;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// 继承系统代理（Windows 注册表 / 环境变量）——默认
    System,
    None,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyConfig {
    pub mode: ProxyMode,
    /// `Custom` 模式使用，例如 `http://127.0.0.1:7890` 或 `socks5://127.0.0.1:1080`
    pub url: String,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self { mode: ProxyMode::System, url: String::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JsRuntimePref {
    Auto,
    Deno,
    Node,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    /// 为空表示使用默认下载目录
    pub download_dir: String,
    pub concurrency: u8,
    pub proxy: ProxyConfig,
    /// 下载 / 解析时是否使用 Firefox 的登录 cookie
    pub use_cookies: bool,
    /// 是否开启“每批下载前自动用 Firefox 打开 YouTube 刷新 Cookie”（防轮换作废/403）
    pub cookie_batch_refresh: bool,
    /// 每批下载个数（默认 3，范围 1..=10）
    pub cookie_batch_size: u8,
    /// 每次打开 YouTube 等待 Cookie 刷新的秒数（默认 8，范围 4..=25）
    pub cookie_refresh_wait_secs: u8,
    /// Firefox profile 目录（绝对路径）；None 表示自动选择默认 profile
    pub firefox_profile: Option<String>,
    pub js_runtime: JsRuntimePref,
    /// GitHub 代理前缀，按顺序尝试，例如 `https://gh-proxy.com/`
    pub github_proxies: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "zh-CN".into(),
            download_dir: String::new(),
            concurrency: 2,
            proxy: ProxyConfig::default(),
            use_cookies: true,
            cookie_batch_refresh: true,
            cookie_batch_size: 3,
            cookie_refresh_wait_secs: 8,
            firefox_profile: None,
            js_runtime: JsRuntimePref::Auto,
            github_proxies: vec!["https://gh-proxy.com/".into(), "https://ghfast.top/".into()],
        }
    }
}

impl Settings {
    pub fn effective_download_dir(&self) -> std::path::PathBuf {
        if self.download_dir.trim().is_empty() {
            paths::default_download_dir()
        } else {
            std::path::PathBuf::from(&self.download_dir)
        }
    }

    pub fn load() -> Settings {
        std::fs::read_to_string(paths::settings_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let p = paths::settings_path();
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(p, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// 规范化来自前端的输入。
    pub fn sanitize(mut self) -> Self {
        self.concurrency = self.concurrency.clamp(1, 6);
        self.cookie_batch_size = self.cookie_batch_size.clamp(1, 10);
        self.cookie_refresh_wait_secs = self.cookie_refresh_wait_secs.clamp(4, 25);
        if self.language != "en" {
            self.language = "zh-CN".into();
        }
        self.github_proxies = self
            .github_proxies
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .map(|s| if s.ends_with('/') { s } else { format!("{s}/") })
            .collect();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let s = Settings::default();
        assert_eq!(s.proxy.mode, ProxyMode::System);
        assert!(s.use_cookies);
        assert!(s.cookie_batch_refresh);
        assert_eq!(s.cookie_batch_size, 3);
        assert_eq!(s.cookie_refresh_wait_secs, 8);
        assert_eq!(s.concurrency, 2);
        assert!(!s.github_proxies.is_empty());
    }

    #[test]
    fn partial_json_falls_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert_eq!(s.language, "en");
        assert_eq!(s.concurrency, 2);
    }

    #[test]
    fn sanitize_clamps_and_normalizes() {
        let mut s = Settings::default();
        s.concurrency = 99;
        s.cookie_batch_size = 0;
        s.cookie_refresh_wait_secs = 99;
        s.language = "xx".into();
        s.github_proxies = vec![" https://a.example ".into(), "ftp://bad".into(), "".into()];
        let s = s.sanitize();
        assert_eq!(s.concurrency, 6);
        assert_eq!(s.cookie_batch_size, 1);
        assert_eq!(s.cookie_refresh_wait_secs, 25);
        assert_eq!(s.language, "zh-CN");
        assert_eq!(s.github_proxies, vec!["https://a.example/".to_string()]);
    }
}
