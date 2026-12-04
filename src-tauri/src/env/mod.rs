pub mod ffmpeg;
pub mod install;
pub mod installer;
pub mod jsruntime;
pub mod resolve;
pub mod ytdlp;

use crate::config::Settings;
use crate::net::proxy::effective_proxy_url;
use jsruntime::JsRuntime;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct ComponentStatus {
    pub id: String,
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    /// "managed" | "system"
    pub origin: Option<String>,
    /// 机器可读的补充说明（前端据此显示提示）
    pub detail: Option<String>,
}

impl ComponentStatus {
    pub fn missing(id: &str) -> Self {
        Self { id: id.into(), installed: false, version: None, path: None, origin: None, detail: None }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EnvReport {
    pub ytdlp: ComponentStatus,
    pub ffmpeg: ComponentStatus,
    pub js: ComponentStatus,
    pub js_found: Vec<JsRuntime>,
    pub proxy: Option<String>,
}

/// 并行检测各组件。
pub async fn scan(settings: &Settings) -> EnvReport {
    let (y, f, (j, found)) = tokio::join!(ytdlp::detect(), ffmpeg::detect(), jsruntime::detect(settings.js_runtime));
    EnvReport { ytdlp: y, ffmpeg: f, js: j, js_found: found, proxy: effective_proxy_url(&settings.proxy) }
}

/// 启动 yt-dlp 所需的全部注入信息。
#[derive(Debug, Clone, Default)]
pub struct RunEnv {
    pub ytdlp: Option<PathBuf>,
    /// yt-dlp 是否为受管的官方 exe（自带 EJS 解题脚本）
    pub ytdlp_managed: bool,
    pub ffmpeg_dir: Option<PathBuf>,
    pub js: Option<JsRuntime>,
    pub proxy: Option<String>,
}

pub async fn resolve_run_env(settings: &Settings) -> RunEnv {
    let found = jsruntime::detect_all().await;
    let yt = ytdlp::locate();
    RunEnv {
        ytdlp_managed: matches!(yt, Some((_, "managed"))),
        ytdlp: yt.map(|(p, _)| p),
        ffmpeg_dir: ffmpeg::locate().map(|(d, _)| d),
        js: jsruntime::choose(settings.js_runtime, &found).cloned(),
        proxy: effective_proxy_url(&settings.proxy),
    }
}
