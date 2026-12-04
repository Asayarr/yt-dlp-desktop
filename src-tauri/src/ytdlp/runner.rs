use crate::env::RunEnv;
use crate::error::{AppError, Result};
use crate::net::download::CancelToken;
use crate::proc::{hide_window, run_capture};
use crate::ytdlp::args::{download_args, info_args, playlist_args, CookieSpec, DownloadRequest};
use crate::ytdlp::errors::{classify, ErrorKind};
use crate::ytdlp::info::{parse_info, parse_playlist, InfoResult, PlaylistResult};
use crate::ytdlp::progress::{parse_line, Event};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct DlDone {
    pub filepath: Option<String>,
}

/// 让 PyInstaller 打包的 yt-dlp 以 UTF-8 输出（否则中文标题在管道里会乱码/报错）。
pub fn child_env() -> Vec<(String, String)> {
    vec![("PYTHONUTF8".into(), "1".into()), ("PYTHONIOENCODING".into(), "utf-8".into())]
}

fn tail(lines: &VecDeque<String>) -> String {
    lines.iter().cloned().collect::<Vec<_>>().join("\n")
}

fn need_ytdlp(env: &RunEnv) -> Result<&Path> {
    env.ytdlp
        .as_deref()
        .ok_or_else(|| AppError::new("no_ytdlp", "yt-dlp is not installed"))
}

/// 解析元数据（`-J`）。
pub async fn fetch_info(env: &RunEnv, cookies: Option<&CookieSpec>, url: &str) -> Result<InfoResult> {
    let exe = need_ytdlp(env)?;
    let args = info_args(env, cookies, url)?;
    let out = run_capture(exe, &args, &child_env(), Duration::from_secs(120)).await?;
    if out.code != Some(0) {
        let kind = classify(&out.stderr);
        return Err(AppError::new(kind.as_str(), out.stderr.trim().to_string()));
    }
    let mut info = parse_info(&out.stdout)?;
    // 成功但 stderr 里提示 n 挑战/JS 运行时问题 => 标记可疑
    if classify(&out.stderr) == ErrorKind::NChallenge {
        info.suspicious_n = true;
    }
    Ok(info)
}

/// 快速展开播放列表（`--flat-playlist -J`）。
pub async fn fetch_playlist(env: &RunEnv, cookies: Option<&CookieSpec>, url: &str) -> Result<PlaylistResult> {
    let exe = need_ytdlp(env)?;
    let args = playlist_args(env, cookies, url)?;
    let out = run_capture(exe, &args, &child_env(), Duration::from_secs(120)).await?;
    if out.code != Some(0) {
        let kind = classify(&out.stderr);
        return Err(AppError::new(kind.as_str(), out.stderr.trim().to_string()));
    }
    parse_playlist(&out.stdout)
}

pub async fn kill_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    let mut cmd = Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    hide_window(&mut cmd);
    if let Ok(mut c) = cmd.spawn() {
        let _ = c.wait().await;
    }
}

/// 运行一次下载。进度事件通过 `on_event` 回调；取消时杀掉整个进程树。
pub async fn run_download(
    env: &RunEnv,
    cookies: Option<&CookieSpec>,
    req: &DownloadRequest,
    out_dir: &Path,
    cancel: &CancelToken,
    pid_slot: &AtomicU32,
    on_event: &(dyn Fn(Event) + Send + Sync),
) -> Result<DlDone> {
    let exe = need_ytdlp(env)?;
    let args = download_args(env, cookies, req, out_dir)?;
    std::fs::create_dir_all(out_dir)?;

    let mut cmd = Command::new(exe);
    cmd.args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    for (k, v) in child_env() {
        cmd.env(k, v);
    }
    hide_window(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::new("spawn", format!("failed to start yt-dlp: {e}")))?;
    let pid = child.id().unwrap_or(0);
    pid_slot.store(pid, Ordering::SeqCst);

    let mut out = BufReader::new(child.stdout.take().expect("piped")).lines();
    let mut err = BufReader::new(child.stderr.take().expect("piped")).lines();
    let (mut out_done, mut err_done) = (false, false);
    let mut err_tail: VecDeque<String> = VecDeque::new();
    let mut final_path: Option<String> = None;

    while !(out_done && err_done) {
        tokio::select! {
            line = out.next_line(), if !out_done => match line {
                Ok(Some(l)) => {
                    let ev = parse_line(&l);
                    if let Event::PostProcess { processor, status, filepath: Some(fp) } = &ev {
                        if processor == "MoveFiles" && status == "finished" {
                            final_path = Some(fp.clone());
                        }
                    }
                    on_event(ev);
                }
                _ => out_done = true,
            },
            line = err.next_line(), if !err_done => match line {
                Ok(Some(l)) => {
                    if err_tail.len() >= 60 { err_tail.pop_front(); }
                    err_tail.push_back(l);
                }
                _ => err_done = true,
            },
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                if cancel.is_cancelled() {
                    kill_tree(pid).await;
                    let _ = child.wait().await;
                    return Err(AppError::cancelled());
                }
            }
        }
    }
    let status = child.wait().await?;
    if cancel.is_cancelled() {
        return Err(AppError::cancelled());
    }
    if !status.success() {
        let t = tail(&err_tail);
        return Err(AppError::new(classify(&t).as_str(), t));
    }
    Ok(DlDone { filepath: final_path })
}
