//! 组件安装器：多变体 → 探测排序 → 官方校验和 → 多源回退下载。

use crate::error::{AppError, Result};
use crate::net::download::{fetch_text, fetch_with_fallback, CancelToken, Options};
use crate::net::mirrors::{expand_candidates, fill, probe_all, rank, Variant};
use crate::net::verify::parse_sha_sums;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
pub struct InstallEvent {
    pub component: String,
    /// probing | checksum | downloading | extracting | verifying | done
    pub stage: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub speed_bps: u64,
    pub source: Option<String>,
    pub message: Option<String>,
}

impl InstallEvent {
    pub fn stage(component: &str, stage: &str) -> Self {
        Self {
            component: component.into(),
            stage: stage.into(),
            downloaded: 0,
            total: None,
            speed_bps: 0,
            source: None,
            message: None,
        }
    }
}

pub struct InstallCtx<'a> {
    pub client: &'a reqwest::Client,
    pub github_proxies: &'a [String],
    pub cancel: &'a CancelToken,
    pub emit: &'a (dyn Fn(InstallEvent) + Send + Sync),
    /// 用户已确认：没有官方校验和也继续
    pub allow_unverified: bool,
    pub opts: Options,
}

#[derive(Debug, Clone)]
pub struct Fetched {
    pub path: PathBuf,
    pub source: String,
    pub official_source: bool,
    /// 是否与**官方**校验和比对通过
    pub verified: bool,
}

/// 依次尝试各变体：探测排序 → 取官方校验和 → 回退下载。
pub async fn fetch_artifact(
    ctx: &InstallCtx<'_>,
    component: &str,
    variants: &[Variant],
    ver: Option<&str>,
    dest_dir: &Path,
) -> Result<Fetched> {
    let mut errors: Vec<String> = Vec::new();
    let mut needs_confirm = false;

    for v in variants {
        if ctx.cancel.is_cancelled() {
            return Err(AppError::cancelled());
        }
        let Some(archive) = fill(&v.archive, ver) else { continue };
        let cands = expand_candidates(&v.urls, &v.extra_urls, ctx.github_proxies, ver);
        if cands.is_empty() {
            continue;
        }

        (ctx.emit)(InstallEvent::stage(component, "probing"));
        let probes = probe_all(ctx.client, &cands, Duration::from_secs(4)).await;
        let ranked = rank(&cands, &probes);

        (ctx.emit)(InstallEvent::stage(component, "checksum"));
        let sums = expand_candidates(&v.checksum_urls, &[], ctx.github_proxies, ver);
        let mut expected: Option<(String, bool)> = None;
        for s in &sums {
            if ctx.cancel.is_cancelled() {
                return Err(AppError::cancelled());
            }
            if let Ok(text) = fetch_text(ctx.client, &s.url, Duration::from_secs(8)).await {
                if let Some(h) = parse_sha_sums(&text, &archive) {
                    expected = Some((h, s.official));
                    break;
                }
            }
        }
        let trusted = matches!(expected, Some((_, true)));
        if !trusted && !ctx.allow_unverified {
            needs_confirm = true;
            errors.push(format!("{}: no official checksum could be obtained", v.name));
            continue;
        }

        let dest = dest_dir.join(&archive);
        let comp = component.to_string();
        let emit = ctx.emit;
        let cb = move |p: crate::net::download::Progress| {
            (emit)(InstallEvent {
                component: comp.clone(),
                stage: "downloading".into(),
                downloaded: p.downloaded,
                total: p.total,
                speed_bps: p.speed_bps,
                source: Some(p.source),
                message: None,
            });
        };
        match fetch_with_fallback(
            ctx.client,
            &ranked,
            expected.as_ref().map(|e| e.0.as_str()),
            &dest,
            &ctx.opts,
            ctx.cancel,
            &cb,
        )
        .await
        {
            Ok(o) => {
                return Ok(Fetched {
                    path: dest,
                    source: o.source,
                    official_source: o.official_source,
                    verified: trusted,
                })
            }
            Err(e) if e.is_cancelled() => return Err(e),
            Err(e) => errors.push(format!("{}: {}", v.name, e.message)),
        }
    }

    if needs_confirm && !ctx.allow_unverified {
        return Err(AppError::new("checksum_unavailable", errors.join("\n")));
    }
    Err(AppError::new(
        "all_sources_failed",
        if errors.is_empty() { "no download sources available".to_string() } else { errors.join("\n") },
    ))
}
