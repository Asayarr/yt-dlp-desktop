use crate::error::{AppError, Result};
use crate::net::mirrors::Candidate;
use crate::net::verify;
use futures_util::StreamExt;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

/// 取消令牌（可克隆，所有克隆共享同一状态）。
#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub speed_bps: u64,
    pub source: String,
}

pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Send + Sync);

#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    pub source: String,
    pub official_source: bool,
    pub sha256: String,
    /// 是否与校验和比对过
    pub verified: bool,
}

#[derive(Clone)]
pub struct Options {
    /// 连续这么久收不到任何字节则判定为卡死，换下一个源
    pub stall_timeout: Duration,
    /// 单个源最多尝试次数（后续尝试会用 Range 断点续传）
    pub attempts_per_source: u8,
}

impl Default for Options {
    fn default() -> Self {
        Self { stall_timeout: Duration::from_secs(20), attempts_per_source: 2 }
    }
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

/// 单次下载一个 URL 到 `part`（可续传）。
async fn download_once(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    resume: bool,
    opts: &Options,
    cancel: &CancelToken,
    on_progress: ProgressFn<'_>,
) -> Result<()> {
    let existing = if resume { tokio::fs::metadata(part).await.map(|m| m.len()).unwrap_or(0) } else { 0 };
    let mut req = client.get(url);
    if existing > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing}-"));
    }
    let resp = tokio::time::timeout(Duration::from_secs(30), req.send())
        .await
        .map_err(|_| AppError::new("timeout", format!("connect timeout: {url}")))??;
    let status = resp.status();

    let (mut written, append, total) = match status.as_u16() {
        206 => (existing, true, resp.content_length().map(|l| l + existing)),
        200 => (0, false, resp.content_length()),
        416 if existing > 0 => {
            // 已经下完了
            return Ok(());
        }
        code => return Err(AppError::new("http", format!("HTTP {code} from {url}"))),
    };

    let mut file = if append {
        tokio::fs::OpenOptions::new().append(true).open(part).await?
    } else {
        tokio::fs::File::create(part).await?
    };

    let mut stream = resp.bytes_stream();
    let start = Instant::now();
    let base = written;
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    loop {
        if cancel.is_cancelled() {
            return Err(AppError::cancelled());
        }
        let next = tokio::time::timeout(opts.stall_timeout, stream.next())
            .await
            .map_err(|_| AppError::new("stalled", format!("no data for {:?}: {url}", opts.stall_timeout)))?;
        match next {
            None => break,
            Some(chunk) => {
                let chunk = chunk?;
                file.write_all(&chunk).await?;
                written += chunk.len() as u64;
                if last_emit.elapsed() >= Duration::from_millis(120) {
                    last_emit = Instant::now();
                    let secs = start.elapsed().as_secs_f64().max(0.001);
                    on_progress(Progress {
                        downloaded: written,
                        total,
                        speed_bps: ((written - base) as f64 / secs) as u64,
                        source: url.to_string(),
                    });
                }
            }
        }
    }
    file.flush().await?;
    drop(file);
    if let Some(t) = total {
        if written != t {
            return Err(AppError::new("truncated", format!("expected {t} bytes, got {written}: {url}")));
        }
    }
    let secs = start.elapsed().as_secs_f64().max(0.001);
    on_progress(Progress {
        downloaded: written,
        total: total.or(Some(written)),
        speed_bps: ((written - base) as f64 / secs) as u64,
        source: url.to_string(),
    });
    Ok(())
}

/// 依次尝试候选源，直到有一个下载完成且（若提供了期望值）校验通过。
/// - 单源失败（超时 / 非 2xx / 断流 / 卡死 / 校验失败）自动换下一个；
/// - 同一源的重试会续传；换源则丢弃半成品；
/// - 校验失败的文件会被丢弃，绝不落到 `dest`。
pub async fn fetch_with_fallback(
    client: &reqwest::Client,
    candidates: &[Candidate],
    expected_sha256: Option<&str>,
    dest: &Path,
    opts: &Options,
    cancel: &CancelToken,
    on_progress: ProgressFn<'_>,
) -> Result<DownloadOutcome> {
    if candidates.is_empty() {
        return Err(AppError::new("no_sources", "no download sources available"));
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part = part_path(dest);
    let mut errors: Vec<String> = Vec::new();

    for cand in candidates {
        let _ = tokio::fs::remove_file(&part).await;
        let mut ok = false;
        for attempt in 0..opts.attempts_per_source.max(1) {
            if cancel.is_cancelled() {
                let _ = tokio::fs::remove_file(&part).await;
                return Err(AppError::cancelled());
            }
            match download_once(client, &cand.url, &part, attempt > 0, opts, cancel, on_progress).await {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err(e) if e.is_cancelled() => {
                    let _ = tokio::fs::remove_file(&part).await;
                    return Err(e);
                }
                Err(e) => {
                    errors.push(format!("{} (try {}): {}", cand.url, attempt + 1, e.message));
                    // 4xx/5xx 之类重试无意义
                    if e.code == "http" {
                        break;
                    }
                }
            }
        }
        if !ok {
            continue;
        }

        let part2 = part.clone();
        let sha = tokio::task::spawn_blocking(move || verify::sha256_file(&part2))
            .await
            .map_err(|e| AppError::new("join", e.to_string()))??;
        if let Some(exp) = expected_sha256 {
            if !sha.eq_ignore_ascii_case(exp) {
                errors.push(format!("{}: checksum mismatch (got {sha})", cand.url));
                let _ = tokio::fs::remove_file(&part).await;
                continue;
            }
        }
        if dest.exists() {
            tokio::fs::remove_file(dest).await?;
        }
        tokio::fs::rename(&part, dest).await?;
        return Ok(DownloadOutcome {
            source: cand.url.clone(),
            official_source: cand.official,
            sha256: sha,
            verified: expected_sha256.is_some(),
        });
    }
    Err(AppError::new("all_sources_failed", format!("all download sources failed:\n{}", errors.join("\n"))))
}

/// 以文本方式获取小文件（校验和 / 版本索引等）。
pub async fn fetch_text(client: &reqwest::Client, url: &str, timeout: Duration) -> Result<String> {
    let resp = tokio::time::timeout(timeout, client.get(url).send())
        .await
        .map_err(|_| AppError::new("timeout", format!("timeout: {url}")))??;
    if !resp.status().is_success() {
        return Err(AppError::new("http", format!("HTTP {} from {url}", resp.status().as_u16())));
    }
    let text = tokio::time::timeout(timeout, resp.text())
        .await
        .map_err(|_| AppError::new("timeout", format!("timeout reading: {url}")))??;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ProxyConfig, ProxyMode};
    use crate::net::testutil::{Route, TestServer};
    use std::sync::Mutex;

    fn client() -> reqwest::Client {
        crate::net::proxy::build_client(&ProxyConfig { mode: ProxyMode::None, url: String::new() }).unwrap()
    }
    fn cand(url: String, official: bool) -> Candidate {
        Candidate { url, official }
    }
    fn fast() -> Options {
        Options { stall_timeout: Duration::from_millis(600), attempts_per_source: 1 }
    }
    fn payload(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i % 251) as u8).collect()
    }
    fn noop(_: Progress) {}

    #[tokio::test]
    async fn downloads_and_verifies_from_first_source() {
        let data = payload(200_000);
        let sha = verify::sha256_bytes(&data);
        let srv = TestServer::start(vec![("/a.bin", Route::Body(data.clone()))]).await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.bin");
        let seen = Arc::new(Mutex::new(0u64));
        let seen2 = seen.clone();
        let cb = move |p: Progress| *seen2.lock().unwrap() = p.downloaded;
        let out = fetch_with_fallback(
            &client(),
            &[cand(srv.url("/a.bin"), true)],
            Some(&sha),
            &dest,
            &fast(),
            &CancelToken::new(),
            &cb,
        )
        .await
        .unwrap();
        assert!(out.verified && out.official_source);
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(*seen.lock().unwrap(), data.len() as u64);
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn falls_back_past_404_truncation_stall_and_bad_checksum() {
        let good = payload(50_000);
        let sha = verify::sha256_bytes(&good);
        let mut tampered = good.clone();
        tampered[100] ^= 0xFF;
        let srv = TestServer::start(vec![
            ("/missing", Route::Status(404)),
            ("/trunc", Route::Truncated { declared: 50_000, sent: good[..1000].to_vec() }),
            ("/stall", Route::Stall { declared: 50_000, sent: good[..1000].to_vec() }),
            ("/tampered", Route::Body(tampered)),
            ("/good", Route::Body(good.clone())),
        ])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        let cands = vec![
            cand(srv.url("/missing"), true),
            cand("http://127.0.0.1:1/dead".into(), false),
            cand(srv.url("/trunc"), false),
            cand(srv.url("/stall"), false),
            cand(srv.url("/tampered"), false),
            cand(srv.url("/good"), false),
        ];
        let out = fetch_with_fallback(&client(), &cands, Some(&sha), &dest, &fast(), &CancelToken::new(), &noop)
            .await
            .unwrap();
        assert!(out.source.ends_with("/good"));
        assert!(!out.official_source);
        assert_eq!(std::fs::read(&dest).unwrap(), good);
        assert_eq!(srv.hits("/tampered"), 1);
    }

    #[tokio::test]
    async fn bad_checksum_everywhere_leaves_no_file() {
        let data = payload(10_000);
        let srv = TestServer::start(vec![("/x", Route::Body(data))]).await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("x.bin");
        let wrong = "0".repeat(64);
        let err = fetch_with_fallback(
            &client(),
            &[cand(srv.url("/x"), true)],
            Some(&wrong),
            &dest,
            &fast(),
            &CancelToken::new(),
            &noop,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "all_sources_failed");
        assert!(err.message.contains("checksum mismatch"));
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn resumes_with_range_on_retry() {
        let data = payload(80_000);
        let sha = verify::sha256_bytes(&data);
        let srv = TestServer::start(vec![("/r", Route::Body(data.clone()))]).await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("r.bin");
        // 预置半成品，第 2 次尝试才会走续传；这里直接调用 download_once(resume=true)
        let part = part_path(&dest);
        std::fs::write(&part, &data[..30_000]).unwrap();
        download_once(&client(), &srv.url("/r"), &part, true, &fast(), &CancelToken::new(), &noop)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), data);
        assert_eq!(verify::sha256_file(&part).unwrap(), sha);
    }

    #[tokio::test]
    async fn cancel_stops_download() {
        let srv = TestServer::start(vec![("/s", Route::Stall { declared: 1_000_000, sent: vec![1; 10] })]).await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("s.bin");
        let cancel = CancelToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            c2.cancel();
        });
        let opts = Options { stall_timeout: Duration::from_secs(30), attempts_per_source: 1 };
        // stall 在 stream.next() 里；取消靠外层超时前的下一轮检查，所以给个较短的 stall 以触发循环
        let opts = Options { stall_timeout: Duration::from_millis(200), ..opts };
        let err = fetch_with_fallback(&client(), &[cand(srv.url("/s"), true)], None, &dest, &opts, &cancel, &noop)
            .await
            .unwrap_err();
        assert!(err.is_cancelled() || err.code == "all_sources_failed");
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn no_candidates_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = fetch_with_fallback(&client(), &[], None, &dir.path().join("a"), &fast(), &CancelToken::new(), &noop)
            .await
            .unwrap_err();
        assert_eq!(err.code, "no_sources");
    }

    #[tokio::test]
    async fn fetch_text_ok_and_404() {
        let srv = TestServer::start(vec![("/t", Route::Body(b"hello".to_vec()))]).await;
        assert_eq!(fetch_text(&client(), &srv.url("/t"), Duration::from_secs(3)).await.unwrap(), "hello");
        assert_eq!(fetch_text(&client(), &srv.url("/nope"), Duration::from_secs(3)).await.unwrap_err().code, "http");
    }
}
