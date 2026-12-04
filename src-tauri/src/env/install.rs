//! 各组件的安装入口：下载（多源+校验）→ 解压/落盘 → 验证可运行。

use crate::env::installer::{fetch_artifact, Fetched, InstallCtx, InstallEvent};
use crate::env::jsruntime::JsKind;
use crate::env::resolve::{parse_deno_listing, parse_node_index};
use crate::env::{ffmpeg, jsruntime, ytdlp};
use crate::error::{AppError, Result};
use crate::net::archive::extract_named;
use crate::net::download::fetch_text;
use crate::net::mirrors::{MirrorTable, Variant};
use crate::paths;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, serde::Serialize)]
pub struct InstallResult {
    pub component: String,
    pub source: String,
    pub official_source: bool,
    pub verified: bool,
}

fn result(component: &str, f: &Fetched) -> InstallResult {
    InstallResult {
        component: component.into(),
        source: f.source.clone(),
        official_source: f.official_source,
        verified: f.verified,
    }
}

fn tmp_for(component: &str) -> std::path::PathBuf {
    paths::temp_dir().join(component)
}

fn done(ctx: &InstallCtx<'_>, component: &str) {
    (ctx.emit)(InstallEvent::stage(component, "done"));
}

fn replace_file(src: &Path, dst: &Path) -> Result<()> {
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    if dst.exists() {
        std::fs::remove_file(dst).map_err(|e| {
            AppError::new("in_use", format!("cannot replace {} (is it running?): {e}", dst.display()))
        })?;
    }
    // 跨盘符时 rename 会失败，退化为复制
    if std::fs::rename(src, dst).is_err() {
        std::fs::copy(src, dst)?;
        let _ = std::fs::remove_file(src);
    }
    Ok(())
}

pub async fn install_ytdlp(ctx: &InstallCtx<'_>) -> Result<InstallResult> {
    let table = MirrorTable::builtin();
    let dir = tmp_for("ytdlp");
    let fetched = fetch_artifact(ctx, "ytdlp", &table.ytdlp, None, &dir).await?;
    (ctx.emit)(InstallEvent::stage("ytdlp", "verifying"));
    let target = paths::ytdlp_exe();
    replace_file(&fetched.path, &target)?;
    if let Err(e) = ytdlp::version_of(&target).await {
        let _ = std::fs::remove_file(&target);
        return Err(AppError::new("verify_failed", format!("installed yt-dlp does not run: {}", e.message)));
    }
    done(ctx, "ytdlp");
    Ok(result("ytdlp", &fetched))
}

pub async fn install_ffmpeg(ctx: &InstallCtx<'_>) -> Result<InstallResult> {
    let table = MirrorTable::builtin();
    let dir = tmp_for("ffmpeg");
    let fetched = fetch_artifact(ctx, "ffmpeg", &table.ffmpeg, None, &dir).await?;
    (ctx.emit)(InstallEvent::stage("ffmpeg", "extracting"));
    let zip = fetched.path.clone();
    let dest = paths::ffmpeg_dir();
    tokio::task::spawn_blocking(move || extract_named(&zip, &dest, &["ffmpeg.exe", "ffprobe.exe"]))
        .await
        .map_err(|e| AppError::new("join", e.to_string()))??;
    let _ = std::fs::remove_file(&fetched.path);
    (ctx.emit)(InstallEvent::stage("ffmpeg", "verifying"));
    let st = ffmpeg::detect().await;
    if !st.installed || st.origin.as_deref() != Some("managed") {
        return Err(AppError::new("verify_failed", "installed ffmpeg does not run"));
    }
    done(ctx, "ffmpeg");
    Ok(result("ffmpeg", &fetched))
}

/// 获取 Deno 最新版本号（仅用于拼 npmmirror 的带版本路径）。
/// 失败返回 None —— 此时模板地址会被跳过，官方 `latest/download` 链接及其 GitHub 代理仍可用。
async fn latest_deno_ver(ctx: &InstallCtx<'_>) -> Option<String> {
    let t = fetch_text(ctx.client, "https://registry.npmmirror.com/-/binary/deno/", Duration::from_secs(8))
        .await
        .ok()?;
    parse_deno_listing(&t)
}

async fn latest_node_ver(ctx: &InstallCtx<'_>) -> Option<String> {
    for url in ["https://nodejs.org/dist/index.json", "https://registry.npmmirror.com/-/binary/node/index.json"] {
        if let Ok(t) = fetch_text(ctx.client, url, Duration::from_secs(10)).await {
            if let Some(v) = parse_node_index(&t) {
                return Some(v);
            }
        }
    }
    None
}

pub async fn install_js(ctx: &InstallCtx<'_>, kind: JsKind) -> Result<InstallResult> {
    let table = MirrorTable::builtin();
    let id = jsruntime::ID;
    let (variants, ver, exe_name, dest_dir): (&Vec<Variant>, Option<String>, &str, std::path::PathBuf) = match kind {
        JsKind::Deno => (&table.deno, latest_deno_ver(ctx).await, "deno.exe", paths::deno_dir()),
        JsKind::Node => {
            let v = latest_node_ver(ctx).await;
            if v.is_none() {
                return Err(AppError::new("no_version", "cannot determine latest Node.js LTS version"));
            }
            (&table.node, v, "node.exe", paths::node_dir())
        }
    };
    let dir = tmp_for(id);
    let fetched = fetch_artifact(ctx, id, variants, ver.as_deref(), &dir).await?;
    (ctx.emit)(InstallEvent::stage(id, "extracting"));
    let zip = fetched.path.clone();
    let dest = dest_dir.clone();
    tokio::task::spawn_blocking(move || extract_named(&zip, &dest, &[exe_name]))
        .await
        .map_err(|e| AppError::new("join", e.to_string()))??;
    let _ = std::fs::remove_file(&fetched.path);
    (ctx.emit)(InstallEvent::stage(id, "verifying"));
    let found = jsruntime::detect_all().await;
    if !found.iter().any(|r| r.kind == kind && r.origin == "managed" && r.supported) {
        return Err(AppError::new("verify_failed", format!("installed {} does not run", kind.as_str())));
    }
    done(ctx, id);
    Ok(result(id, &fetched))
}

fn copy_overwrite(src: &Path, dst: &Path) -> Result<()> {
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = dst.with_extension("exe.tmp");
    std::fs::copy(src, &tmp)?;
    replace_file(&tmp, dst)
}

/// 从用户手动选择的本地 `.zip` 压缩包或 `.exe` 可执行文件安装受管组件（解决弱网下用户自行用浏览器/下载器下好文件后的导入需求）。
pub async fn import_local_path(component: &str, picked: &Path) -> Result<InstallResult> {
    if !picked.is_file() {
        return Err(AppError::new("not_found", format!("file not found: {}", picked.display())));
    }
    let ext = picked
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let src_label = picked.to_string_lossy().into_owned();

    match component {
        "ytdlp" => {
            if ext != "exe" {
                return Err(AppError::new("bad_file", "please select yt-dlp.exe"));
            }
            let target = paths::ytdlp_exe();
            copy_overwrite(picked, &target)?;
            if let Err(e) = ytdlp::version_of(&target).await {
                let _ = std::fs::remove_file(&target);
                return Err(AppError::new("verify_failed", format!("selected file is not a valid yt-dlp.exe: {}", e.message)));
            }
        }
        "ffmpeg" => {
            let dest = paths::ffmpeg_dir();
            if ext == "zip" {
                let zip = picked.to_path_buf();
                let d2 = dest.clone();
                tokio::task::spawn_blocking(move || extract_named(&zip, &d2, &["ffmpeg.exe", "ffprobe.exe"]))
                    .await
                    .map_err(|e| AppError::new("join", e.to_string()))??;
            } else if ext == "exe" {
                let parent = picked
                    .parent()
                    .ok_or_else(|| AppError::new("bad_file", "invalid directory"))?;
                let ff = parent.join("ffmpeg.exe");
                let fp = parent.join("ffprobe.exe");
                if !ff.is_file() || !fp.is_file() {
                    return Err(AppError::new(
                        "bad_file",
                        "both ffmpeg.exe and ffprobe.exe must exist in the same folder",
                    ));
                }
                copy_overwrite(&ff, &dest.join("ffmpeg.exe"))?;
                copy_overwrite(&fp, &dest.join("ffprobe.exe"))?;
            } else {
                return Err(AppError::new("bad_file", "please select an ffmpeg .zip archive or ffmpeg.exe"));
            }
            let st = ffmpeg::detect().await;
            if !st.installed || st.origin.as_deref() != Some("managed") {
                return Err(AppError::new("verify_failed", "imported ffmpeg failed verification"));
            }
        }
        "jsruntime" => {
            if ext == "zip" {
                let zip = picked.to_path_buf();
                let deno_dest = paths::deno_dir();
                let tried_deno = tokio::task::spawn_blocking(move || extract_named(&zip, &deno_dest, &["deno.exe"]))
                    .await
                    .map_err(|e| AppError::new("join", e.to_string()))?;
                if tried_deno.is_err() {
                    let zip2 = picked.to_path_buf();
                    let node_dest = paths::node_dir();
                    tokio::task::spawn_blocking(move || extract_named(&zip2, &node_dest, &["node.exe"]))
                        .await
                        .map_err(|e| AppError::new("join", e.to_string()))??;
                }
            } else if ext == "exe" {
                let fname = picked
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if fname.contains("node") {
                    copy_overwrite(picked, &paths::node_dir().join("node.exe"))?;
                } else {
                    copy_overwrite(picked, &paths::deno_dir().join("deno.exe"))?;
                }
            } else {
                return Err(AppError::new("bad_file", "please select a Deno/Node .zip archive or deno.exe / node.exe"));
            }
            let found = jsruntime::detect_all().await;
            if !found.iter().any(|r| r.origin == "managed" && r.supported) {
                return Err(AppError::new("verify_failed", "imported JavaScript runtime is invalid or too old"));
            }
        }
        other => return Err(AppError::new("unknown_component", format!("unknown component: {other}"))),
    }

    Ok(InstallResult {
        component: component.into(),
        source: src_label,
        official_source: false,
        verified: false,
    })
}
