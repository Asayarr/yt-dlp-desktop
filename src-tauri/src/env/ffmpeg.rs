use crate::env::ComponentStatus;
use crate::paths;
use crate::proc::{run_capture, which};
use std::path::PathBuf;
use std::time::Duration;

pub const ID: &str = "ffmpeg";

/// 返回 (ffmpeg 所在目录, 来源)。受管目录要求 ffmpeg 与 ffprobe 同时存在。
pub fn locate() -> Option<(PathBuf, &'static str)> {
    let dir = paths::ffmpeg_dir();
    if dir.join("ffmpeg.exe").is_file() && dir.join("ffprobe.exe").is_file() {
        return Some((dir, "managed"));
    }
    let ff = which("ffmpeg")?;
    Some((ff.parent()?.to_path_buf(), "system"))
}

/// `ffmpeg version N-12345-gabcdef-... Copyright` / `ffmpeg version 7.1.1-essentials_build-www.gyan.dev`
pub fn parse_version(out: &str) -> Option<String> {
    let line = out.lines().next()?;
    let rest = line.trim().strip_prefix("ffmpeg version ")?;
    rest.split_whitespace().next().map(|s| s.to_string())
}

pub async fn detect() -> ComponentStatus {
    let Some((dir, origin)) = locate() else { return ComponentStatus::missing(ID) };
    let exe = dir.join("ffmpeg.exe");
    match run_capture(&exe, &["-version".into()], &[], Duration::from_secs(20)).await {
        Ok(o) if o.code == Some(0) => ComponentStatus {
            id: ID.into(),
            installed: true,
            version: parse_version(&o.stdout),
            path: Some(dir.to_string_lossy().into_owned()),
            origin: Some(origin.into()),
            detail: None,
        },
        _ => ComponentStatus {
            id: ID.into(),
            installed: false,
            version: None,
            path: Some(dir.to_string_lossy().into_owned()),
            origin: Some(origin.into()),
            detail: Some("broken".into()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(
            parse_version("ffmpeg version N-118000-g1234abcd-20251001 Copyright (c) 2000-2025\nbuilt with gcc").as_deref(),
            Some("N-118000-g1234abcd-20251001")
        );
        assert_eq!(
            parse_version("ffmpeg version 7.1.1-essentials_build-www.gyan.dev Copyright").as_deref(),
            Some("7.1.1-essentials_build-www.gyan.dev")
        );
        assert_eq!(parse_version("nope"), None);
    }
}
