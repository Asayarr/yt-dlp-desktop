use crate::env::ComponentStatus;
use crate::error::Result;
use crate::paths;
use crate::proc::{first_version, run_capture, which};
use std::path::PathBuf;
use std::time::Duration;

pub const ID: &str = "ytdlp";

/// 受管优先，其次 PATH。返回 (路径, 来源)。
pub fn locate() -> Option<(PathBuf, &'static str)> {
    let managed = paths::ytdlp_exe();
    if managed.is_file() {
        return Some((managed, "managed"));
    }
    which("yt-dlp").map(|p| (p, "system"))
}

pub async fn version_of(exe: &std::path::Path) -> Result<String> {
    let out = run_capture(exe, &["--version".into()], &[], Duration::from_secs(20)).await?;
    first_version(&out.stdout)
        .ok_or_else(|| crate::error::AppError::new("bad_version", format!("cannot parse version from: {}", out.stdout.trim())))
}

pub async fn detect() -> ComponentStatus {
    match locate() {
        None => ComponentStatus::missing(ID),
        Some((path, origin)) => match version_of(&path).await {
            Ok(v) => ComponentStatus {
                id: ID.into(),
                installed: true,
                version: Some(v),
                path: Some(path.to_string_lossy().into_owned()),
                origin: Some(origin.into()),
                // 系统里的 yt-dlp 可能是 pip 安装（不带 EJS 解题脚本），建议改用官方 exe
                detail: (origin == "system").then(|| "system_may_lack_ejs".into()),
            },
            Err(e) => ComponentStatus {
                id: ID.into(),
                installed: false,
                version: None,
                path: Some(path.to_string_lossy().into_owned()),
                origin: Some(origin.into()),
                detail: Some(format!("broken: {}", e.message)),
            },
        },
    }
}
