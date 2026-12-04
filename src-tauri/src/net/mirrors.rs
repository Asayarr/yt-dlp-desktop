use crate::error::Result;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// 一种可下载的“变体”（同一个组件的一套来源 + 校验文件）。
#[derive(Debug, Clone, Deserialize)]
pub struct Variant {
    pub name: String,
    /// 校验和文件中使用的文件名（可含 `{ver}`）
    pub archive: String,
    /// 官方地址（第一个应为官方源）。以 `https://github.com/` 开头的会自动叠加 GitHub 代理前缀
    pub urls: Vec<String>,
    /// 额外的静态镜像（如 npmmirror），视为非官方
    #[serde(default)]
    pub extra_urls: Vec<String>,
    /// 官方校验和文件地址
    #[serde(default)]
    pub checksum_urls: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MirrorTable {
    pub ytdlp: Vec<Variant>,
    pub ffmpeg: Vec<Variant>,
    pub deno: Vec<Variant>,
    pub node: Vec<Variant>,
}

impl MirrorTable {
    pub fn builtin() -> Self {
        serde_json::from_str(include_str!("../../resources/mirrors.default.json"))
            .expect("built-in mirrors.default.json must be valid")
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Candidate {
    pub url: String,
    /// 是否为官方直连地址（非第三方代理/镜像）
    pub official: bool,
}

const GITHUB_PREFIX: &str = "https://github.com/";

/// 替换 `{ver}`；模板含 `{ver}` 而未提供版本则返回 None。
pub fn fill(template: &str, ver: Option<&str>) -> Option<String> {
    if template.contains("{ver}") {
        ver.map(|v| template.replace("{ver}", v))
    } else {
        Some(template.to_string())
    }
}

/// 展开候选下载地址：官方源在前；GitHub 地址再按顺序叠加代理前缀；最后是额外镜像。
pub fn expand_candidates(
    urls: &[String],
    extra: &[String],
    github_proxies: &[String],
    ver: Option<&str>,
) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    let mut push = |c: Candidate| {
        if !out.iter().any(|x| x.url == c.url) {
            out.push(c);
        }
    };
    for u in urls {
        let Some(u) = fill(u, ver) else { continue };
        push(Candidate { url: u.clone(), official: true });
        if u.starts_with(GITHUB_PREFIX) {
            for p in github_proxies {
                push(Candidate { url: format!("{p}{u}"), official: false });
            }
        }
    }
    for u in extra {
        if let Some(u) = fill(u, ver) {
            push(Candidate { url: u, official: false });
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct ProbeResult {
    pub url: String,
    pub official: bool,
    pub ok: bool,
    pub status: Option<u16>,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

async fn probe_one(client: &reqwest::Client, c: &Candidate, timeout: Duration) -> ProbeResult {
    let start = Instant::now();
    let mut res = ProbeResult {
        url: c.url.clone(),
        official: c.official,
        ok: false,
        status: None,
        latency_ms: None,
        error: None,
    };
    // 先 HEAD；部分代理不支持 HEAD，则退化为 Range 0-0 的 GET
    let head = tokio::time::timeout(timeout, client.head(&c.url).send()).await;
    let outcome = match head {
        Ok(Ok(r)) if r.status().is_success() => Ok(r.status().as_u16()),
        _ => {
            let get = tokio::time::timeout(
                timeout,
                client.get(&c.url).header(reqwest::header::RANGE, "bytes=0-0").send(),
            )
            .await;
            match get {
                Ok(Ok(r)) if r.status().is_success() => Ok(r.status().as_u16()),
                Ok(Ok(r)) => Err((Some(r.status().as_u16()), format!("HTTP {}", r.status()))),
                Ok(Err(e)) => Err((None, e.to_string())),
                Err(_) => Err((None, "timeout".to_string())),
            }
        }
    };
    match outcome {
        Ok(status) => {
            res.ok = true;
            res.status = Some(status);
            res.latency_ms = Some(start.elapsed().as_millis() as u64);
        }
        Err((status, msg)) => {
            res.status = status;
            res.error = Some(msg);
        }
    }
    res
}

/// 并发探测所有候选地址的可达性与延迟。
pub async fn probe_all(
    client: &reqwest::Client,
    cands: &[Candidate],
    timeout: Duration,
) -> Vec<ProbeResult> {
    join_all(cands.iter().map(|c| probe_one(client, c, timeout))).await
}

/// 排序：可达的按实测延迟最低优先（同延迟时官方源优先）；不可达的保持原序垫底。
/// （所有第三方镜像下载仍强制核对官方 SHA-256 校验和，因此最快镜像优先既快又安全。）
pub fn rank(cands: &[Candidate], probes: &[ProbeResult]) -> Vec<Candidate> {
    let latency = |c: &Candidate| -> Option<u64> {
        probes.iter().find(|p| p.url == c.url && p.ok).and_then(|p| p.latency_ms)
    };
    let mut reachable: Vec<(usize, &Candidate, u64)> = cands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| latency(c).map(|l| (i, c, l)))
        .collect();
    reachable.sort_by_key(|(i, c, l)| (*l, !c.official, *i));
    let mut out: Vec<Candidate> = reachable.iter().map(|(_, c, _)| (*c).clone()).collect();
    for c in cands {
        if latency(c).is_none() {
            out.push(c.clone());
        }
    }
    out
}

/// 一步到位：探测并排序。
pub async fn probe_and_rank(
    client: &reqwest::Client,
    cands: &[Candidate],
    timeout: Duration,
) -> Result<Vec<Candidate>> {
    let probes = probe_all(client, cands, timeout).await;
    Ok(rank(cands, &probes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ProxyConfig, ProxyMode};
    use crate::net::testutil::{Route, TestServer};

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn builtin_table_parses_and_is_complete() {
        let t = MirrorTable::builtin();
        assert_eq!(t.ytdlp.len(), 1);
        assert!(t.ffmpeg.len() >= 2);
        for v in t.ytdlp.iter().chain(&t.ffmpeg).chain(&t.deno).chain(&t.node) {
            assert!(!v.urls.is_empty(), "{} has no urls", v.name);
            assert!(v.urls[0].starts_with("https://"), "first url must be official https");
            assert!(!v.checksum_urls.is_empty(), "{} must have official checksum urls", v.name);
        }
    }

    #[test]
    fn fill_requires_version_when_templated() {
        assert_eq!(fill("a/{ver}/b", Some("v1")).as_deref(), Some("a/v1/b"));
        assert_eq!(fill("a/{ver}/b", None), None);
        assert_eq!(fill("plain", None).as_deref(), Some("plain"));
    }

    #[test]
    fn expands_official_then_proxies_then_extra() {
        let c = expand_candidates(
            &s(&["https://github.com/a/b.zip", "https://other.example/b.zip"]),
            &s(&["https://mirror.example/{ver}/b.zip"]),
            &s(&["https://p1.example/", "https://p2.example/"]),
            Some("v9"),
        );
        let urls: Vec<&str> = c.iter().map(|x| x.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "https://github.com/a/b.zip",
                "https://p1.example/https://github.com/a/b.zip",
                "https://p2.example/https://github.com/a/b.zip",
                "https://other.example/b.zip",
                "https://mirror.example/v9/b.zip",
            ]
        );
        assert!(c[0].official && !c[1].official && c[3].official && !c[4].official);
    }

    #[test]
    fn skips_templates_without_version() {
        let c = expand_candidates(&s(&["https://x.example/{ver}.zip"]), &[], &[], None);
        assert!(c.is_empty());
    }

    fn cand(url: &str, official: bool) -> Candidate {
        Candidate { url: url.into(), official }
    }
    fn pr(url: &str, ok: bool, lat: u64) -> ProbeResult {
        ProbeResult {
            url: url.into(),
            official: false,
            ok,
            status: None,
            latency_ms: ok.then_some(lat),
            error: None,
        }
    }

    #[test]
    fn rank_prefers_fastest_reachable_and_breaks_ties_with_official() {
        let cands = vec![cand("o", true), cand("m1", false), cand("m2", false), cand("m3", false)];
        let probes = vec![pr("o", true, 900), pr("m1", false, 0), pr("m2", true, 50), pr("m3", true, 20)];
        let ranked: Vec<String> = rank(&cands, &probes).into_iter().map(|c| c.url).collect();
        assert_eq!(ranked, vec!["m3", "m2", "o", "m1"]);

        // 延迟相同时官方源优先
        let ties = vec![pr("o", true, 30), pr("m1", true, 30)];
        let ranked_tie: Vec<String> = rank(&cands[..2], &ties).into_iter().map(|c| c.url).collect();
        assert_eq!(ranked_tie, vec!["o", "m1"]);
    }

    #[test]
    fn rank_falls_back_to_mirrors_when_official_down() {
        let cands = vec![cand("o", true), cand("m1", false), cand("m2", false)];
        let probes = vec![pr("o", false, 0), pr("m1", true, 80), pr("m2", true, 30)];
        let ranked: Vec<String> = rank(&cands, &probes).into_iter().map(|c| c.url).collect();
        assert_eq!(ranked, vec!["m2", "m1", "o"]);
    }

    fn client() -> reqwest::Client {
        crate::net::proxy::build_client(&ProxyConfig { mode: ProxyMode::None, url: String::new() }).unwrap()
    }

    #[tokio::test]
    async fn probe_classifies_ok_404_and_dead() {
        let srv = TestServer::start(vec![
            ("/ok", Route::Body(vec![1, 2, 3])),
            ("/missing", Route::Status(404)),
        ])
        .await;
        let cands = vec![
            cand(&srv.url("/ok"), true),
            cand(&srv.url("/missing"), false),
            cand("http://127.0.0.1:1/never", false),
        ];
        let res = probe_all(&client(), &cands, Duration::from_secs(3)).await;
        assert!(res[0].ok && res[0].latency_ms.is_some());
        assert!(!res[1].ok && res[1].status == Some(404));
        assert!(!res[2].ok && res[2].error.is_some());
    }
}
