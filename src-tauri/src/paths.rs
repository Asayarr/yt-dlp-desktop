use std::path::PathBuf;

/// 数据根目录：`%LOCALAPPDATA%\yt-dlp-desktop`。
/// 环境变量 `YTDD_DATA_DIR` 可覆盖（测试 / 端到端验证用，便于从“空目录”开始）。
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("YTDD_DATA_DIR") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("yt-dlp-desktop")
}

/// 受管工具目录（yt-dlp / ffmpeg / deno / node 都装在这里，不改系统 PATH）。
pub fn tools_dir() -> PathBuf {
    data_dir().join("tools")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn temp_dir() -> PathBuf {
    data_dir().join("tmp")
}

pub fn ytdlp_exe() -> PathBuf {
    tools_dir().join("yt-dlp.exe")
}
pub fn ffmpeg_dir() -> PathBuf {
    tools_dir().join("ffmpeg")
}
pub fn deno_dir() -> PathBuf {
    tools_dir().join("deno")
}
pub fn node_dir() -> PathBuf {
    tools_dir().join("node")
}

/// 默认下载目录：用户的“下载”文件夹，取不到则退回到 data_dir。
pub fn default_download_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads"))
        .unwrap_or_else(|| data_dir().join("downloads"))
}
