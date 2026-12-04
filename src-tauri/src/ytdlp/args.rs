//! 构建 yt-dlp 参数。原则：全部用参数数组（不经过 shell），URL 只允许 http/https 且放在 `--` 之后。

use crate::env::jsruntime::js_runtimes_arg;
use crate::env::RunEnv;
use crate::error::{AppError, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// 进度行前缀（解析端用同样的常量）
pub const DL_PREFIX: &str = "ytdd:";
pub const PP_PREFIX: &str = "ytdd-pp:";

pub const DL_TEMPLATE: &str = "download:ytdd:%(progress.status)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s";
pub const PP_TEMPLATE: &str = "postprocess:ytdd-pp:%(progress.postprocessor)s|%(progress.status)s|%(info.filepath)s";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CookieSpec {
    /// Firefox profile 目录；None 表示让 yt-dlp 自己找默认 profile
    pub profile: Option<String>,
}

impl CookieSpec {
    /// `firefox` 或 `firefox:<profile>`（profile 里的盘符冒号 yt-dlp 能正确处理）
    pub fn browser_arg(&self) -> String {
        match &self.profile {
            Some(p) if !p.trim().is_empty() => format!("firefox:{p}"),
            _ => "firefox".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Video,
    Audio,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    pub mode: Mode,
    /// 视频最大高度（None = 最佳）
    pub height: Option<u32>,
    /// 音频格式：mp3 | m4a | opus（默认 mp3）
    pub audio_format: Option<String>,
}

/// 只接受 http/https，且必须有主机名；拒绝以 `-` 开头（防止被当成选项）与含空白字符。
pub fn validate_url(raw: &str) -> Result<String> {
    let s = raw.trim();
    if s.is_empty() || s.starts_with('-') || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::new("bad_url", "invalid URL"));
    }
    let u = url::Url::parse(s).map_err(|_| AppError::new("bad_url", "invalid URL"))?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return Err(AppError::new("bad_url", "only http/https URLs are supported"));
    }
    Ok(u.to_string())
}

/// 每个 yt-dlp 子进程都带齐的公共参数。
pub fn common_args(env: &RunEnv, cookies: Option<&CookieSpec>) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "--ignore-config".into(), // 不受用户已有 yt-dlp 配置影响，行为可复现
        "--no-cache-dir".into(),  // 避免旧会话缓存导致刷新 Cookie 后仍报 403
        "--no-colors".into(),
        "--encoding".into(),
        "utf-8".into(),
    ];
    if let Some(d) = &env.ffmpeg_dir {
        a.push("--ffmpeg-location".into());
        a.push(d.to_string_lossy().into_owned());
    }
    if let Some(js) = &env.js {
        a.push("--js-runtimes".into());
        a.push(js_runtimes_arg(js));
    }
    if !env.ytdlp_managed {
        // 非官方 exe（如 pip 安装）可能没带 EJS 解题脚本，允许从 GitHub 拉取
        a.push("--remote-components".into());
        a.push("ejs:github".into());
    }
    if let Some(p) = &env.proxy {
        a.push("--proxy".into());
        a.push(p.clone());
    }
    if let Some(c) = cookies {
        a.push("--cookies-from-browser".into());
        a.push(c.browser_arg());
    }
    a
}

/// 解析元数据：`-J --no-playlist`
pub fn info_args(env: &RunEnv, cookies: Option<&CookieSpec>, url: &str) -> Result<Vec<String>> {
    let url = validate_url(url)?;
    let mut a = common_args(env, cookies);
    a.extend(["-J".into(), "--no-playlist".into(), "--".into(), url]);
    Ok(a)
}

/// 快速展开播放列表：`--flat-playlist -J`（只取条目列表，不逐条请求详情，省时且不额外消耗 Cookie 轮换次数）
pub fn playlist_args(env: &RunEnv, cookies: Option<&CookieSpec>, url: &str) -> Result<Vec<String>> {
    let url = validate_url(url)?;
    let mut a = common_args(env, cookies);
    a.extend(["--flat-playlist".into(), "-J".into(), "--".into(), url]);
    Ok(a)
}

pub fn audio_format(req: &DownloadRequest) -> &'static str {
    match req.audio_format.as_deref() {
        Some("m4a") => "m4a",
        Some("opus") => "opus",
        _ => "mp3",
    }
}

/// 下载参数
pub fn download_args(
    env: &RunEnv,
    cookies: Option<&CookieSpec>,
    req: &DownloadRequest,
    out_dir: &Path,
) -> Result<Vec<String>> {
    let url = validate_url(&req.url)?;
    let mut a = common_args(env, cookies);
    a.extend([
        "--newline".into(),
        "--no-playlist".into(),
        "-N".into(),
        "4".into(),
        "--progress-template".into(),
        DL_TEMPLATE.into(),
        "--progress-template".into(),
        PP_TEMPLATE.into(),
        "-P".into(),
        out_dir.to_string_lossy().into_owned(),
        "-o".into(),
        "%(title).150B [%(id)s].%(ext)s".into(),
    ]);
    match req.mode {
        Mode::Video => {
            let sel = match req.height {
                Some(h) => format!("bv*[height<={h}]+ba/b[height<={h}]/bv*+ba/b"),
                None => "bv*+ba/b".to_string(),
            };
            a.extend([
                "-f".into(),
                sel,
                "-S".into(),
                "res,ext:mp4:m4a".into(),
                "--merge-output-format".into(),
                "mp4".into(),
            ]);
        }
        Mode::Audio => {
            a.extend([
                "-f".into(),
                "ba/b".into(),
                "-x".into(),
                "--audio-format".into(),
                audio_format(req).into(),
                "--audio-quality".into(),
                "0".into(),
            ]);
        }
    }
    a.push("--".into());
    a.push(url);
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::jsruntime::{JsKind, JsRuntime};
    use std::path::PathBuf;

    fn env_full() -> RunEnv {
        RunEnv {
            ytdlp: Some(PathBuf::from("C:\\t\\yt-dlp.exe")),
            ytdlp_managed: true,
            ffmpeg_dir: Some(PathBuf::from("C:\\t\\ffmpeg")),
            js: Some(JsRuntime {
                kind: JsKind::Deno,
                path: PathBuf::from("C:\\t\\deno\\deno.exe"),
                version: "2.9.8".into(),
                origin: "managed".into(),
                supported: true,
            }),
            proxy: Some("http://127.0.0.1:16895".into()),
        }
    }

    fn pos(a: &[String], s: &str) -> usize {
        a.iter().position(|x| x == s).unwrap_or_else(|| panic!("missing {s} in {a:?}"))
    }

    #[test]
    fn validates_urls() {
        assert!(validate_url("https://www.youtube.com/watch?v=abc").is_ok());
        assert!(validate_url("  http://example.com/a  ").is_ok());
        for bad in [
            "",
            "ftp://x.com/a",
            "file:///C:/x",
            "javascript:alert(1)",
            "--exec calc",
            "-o x",
            "https://a.com/ b",
            "https://a.com/\nb",
            "not a url",
            "https://",
        ] {
            assert!(validate_url(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn common_args_inject_everything() {
        let a = common_args(&env_full(), Some(&CookieSpec { profile: Some("C:\\ff\\p1".into()) }));
        assert_eq!(a[pos(&a, "--ffmpeg-location") + 1], "C:\\t\\ffmpeg");
        assert_eq!(a[pos(&a, "--js-runtimes") + 1], "deno:C:\\t\\deno\\deno.exe");
        assert_eq!(a[pos(&a, "--proxy") + 1], "http://127.0.0.1:16895");
        assert_eq!(a[pos(&a, "--cookies-from-browser") + 1], "firefox:C:\\ff\\p1");
        assert!(a.contains(&"--ignore-config".to_string()));
        assert!(!a.contains(&"--remote-components".to_string()));
    }

    #[test]
    fn system_ytdlp_gets_remote_components() {
        let mut e = env_full();
        e.ytdlp_managed = false;
        let a = common_args(&e, None);
        assert_eq!(a[pos(&a, "--remote-components") + 1], "ejs:github");
        assert!(!a.contains(&"--cookies-from-browser".to_string()));
    }

    #[test]
    fn minimal_env_has_no_optional_flags() {
        let a = common_args(&RunEnv { ytdlp_managed: true, ..Default::default() }, None);
        for f in ["--ffmpeg-location", "--js-runtimes", "--proxy", "--cookies-from-browser"] {
            assert!(!a.contains(&f.to_string()), "{f} should be absent");
        }
    }

    #[test]
    fn cookie_arg_forms() {
        assert_eq!(CookieSpec { profile: None }.browser_arg(), "firefox");
        assert_eq!(CookieSpec { profile: Some(" ".into()) }.browser_arg(), "firefox");
    }

    #[test]
    fn url_goes_after_double_dash_and_cannot_be_an_option() {
        let req = DownloadRequest { url: "https://a.com/v".into(), mode: Mode::Video, height: None, audio_format: None };
        let a = download_args(&RunEnv::default(), None, &req, Path::new("C:\\out")).unwrap();
        assert_eq!(a[a.len() - 2], "--");
        assert_eq!(a[a.len() - 1], "https://a.com/v");
        let evil = DownloadRequest { url: "--exec calc.exe".into(), ..req.clone() };
        assert!(download_args(&RunEnv::default(), None, &evil, Path::new("C:\\out")).is_err());
        assert!(info_args(&RunEnv::default(), None, "-J").is_err());
    }

    #[test]
    fn video_height_selector() {
        let req = DownloadRequest { url: "https://a.com/v".into(), mode: Mode::Video, height: Some(720), audio_format: None };
        let a = download_args(&RunEnv::default(), None, &req, Path::new("C:\\out")).unwrap();
        assert_eq!(a[pos(&a, "-f") + 1], "bv*[height<=720]+ba/b[height<=720]/bv*+ba/b");
        assert_eq!(a[pos(&a, "-S") + 1], "res,ext:mp4:m4a");
        assert_eq!(a[pos(&a, "--merge-output-format") + 1], "mp4");
        assert_eq!(a[pos(&a, "-P") + 1], "C:\\out");
        let best = DownloadRequest { height: None, ..req };
        let a = download_args(&RunEnv::default(), None, &best, Path::new("C:\\out")).unwrap();
        assert_eq!(a[pos(&a, "-f") + 1], "bv*+ba/b");
    }

    #[test]
    fn audio_modes() {
        let mk = |f: Option<&str>| DownloadRequest {
            url: "https://a.com/v".into(),
            mode: Mode::Audio,
            height: None,
            audio_format: f.map(|s| s.to_string()),
        };
        for (inp, exp) in [(None, "mp3"), (Some("m4a"), "m4a"), (Some("opus"), "opus"), (Some("flac; rm -rf"), "mp3")] {
            let a = download_args(&RunEnv::default(), None, &mk(inp), Path::new("C:\\o")).unwrap();
            assert!(a.contains(&"-x".to_string()));
            assert_eq!(a[pos(&a, "--audio-format") + 1], exp);
        }
    }

    #[test]
    fn progress_templates_carry_expected_prefixes() {
        assert!(DL_TEMPLATE.starts_with(&format!("download:{DL_PREFIX}")));
        assert!(PP_TEMPLATE.starts_with(&format!("postprocess:{PP_PREFIX}")));
    }
}
