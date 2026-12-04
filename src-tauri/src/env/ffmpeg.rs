use crate::env::ComponentStatus;
use crate::paths;
use crate::proc::{run_capture, which};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ID: &str = "ffmpeg";

fn has_ffmpeg_pair(dir: &Path) -> bool {
    dir.join("ffmpeg.exe").is_file() && dir.join("ffprobe.exe").is_file()
}

/// 扫描常见解压/安装位置（应对用户自己解压到 C:/D:/Downloads 但未配系统 PATH 的情况）。
fn scan_common_dirs() -> Option<PathBuf> {
    let mut fixed: Vec<PathBuf> = vec![
        PathBuf::from("C:\\ffmpeg\\bin"),
        PathBuf::from("D:\\ffmpeg\\bin"),
    ];
    if let Some(up) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        fixed.push(up.join("scoop\\apps\\ffmpeg\\current\\bin"));
        fixed.push(up.join("scoop\\shims"));
    }
    if let Some(pd) = std::env::var_os("ProgramData").map(PathBuf::from) {
        fixed.push(pd.join("chocolatey\\bin"));
    }
    for d in fixed {
        if has_ffmpeg_pair(&d) {
            return Some(d);
        }
    }

    // 扫描常见根目录与 Downloads 下以 ffmpeg 开头的文件夹（如 D:\ffmpeg-master-latest-win64-gpl\bin）
    let mut roots: Vec<PathBuf> = vec![PathBuf::from("C:\\"), PathBuf::from("D:\\"), PathBuf::from("E:\\")];
    if let Some(up) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        roots.push(up.join("Downloads"));
    }
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.starts_with("ffmpeg") {
                continue;
            }
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let bin = p.join("bin");
            if has_ffmpeg_pair(&bin) {
                return Some(bin);
            }
            if has_ffmpeg_pair(&p) {
                return Some(p);
            }
        }
    }
    None
}

/// 返回 (ffmpeg 所在目录, 来源)。优先级：受管目录 > 系统 PATH > 常见解压目录自动发现。
pub fn locate() -> Option<(PathBuf, &'static str)> {
    let dir = paths::ffmpeg_dir();
    if has_ffmpeg_pair(&dir) {
        return Some((dir, "managed"));
    }
    if let Some(ff) = which("ffmpeg") {
        if let Some(parent) = ff.parent() {
            return Some((parent.to_path_buf(), "system"));
        }
    }
    // 测试环境下若显式重定向了 YTDD_DATA_DIR，不额外扫宿主机盘符以免干扰空目录测试
    if std::env::var_os("YTDD_DATA_DIR").is_none() {
        if let Some(common) = scan_common_dirs() {
            return Some((common, "system"));
        }
    }
    None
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

    #[test]
    fn pair_check_requires_both_binaries() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("ffmpeg.exe"), b"x").unwrap();
        assert!(!has_ffmpeg_pair(d.path()));
        std::fs::write(d.path().join("ffprobe.exe"), b"x").unwrap();
        assert!(has_ffmpeg_pair(d.path()));
    }
}
