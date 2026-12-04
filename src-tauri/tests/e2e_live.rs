//! 真实网络端到端验证（默认 `#[ignore]`，通过 `cargo test --test e2e_live -- --ignored --nocapture` 执行）。

use std::sync::atomic::AtomicU32;
use std::time::Duration;
use yt_dlp_desktop_lib::commands::{cookie_spec, SELFTEST_URL};
use yt_dlp_desktop_lib::config::{JsRuntimePref, Settings};
use yt_dlp_desktop_lib::env::install::{install_ffmpeg, install_js, install_ytdlp};
use yt_dlp_desktop_lib::env::installer::{InstallCtx, InstallEvent};
use yt_dlp_desktop_lib::env::jsruntime::JsKind;
use yt_dlp_desktop_lib::env::{resolve_run_env, scan};
use yt_dlp_desktop_lib::firefox;
use yt_dlp_desktop_lib::net::download::{CancelToken, Options};
use yt_dlp_desktop_lib::net::mirrors::Candidate;
use yt_dlp_desktop_lib::net::proxy::build_client;
use yt_dlp_desktop_lib::paths;
use yt_dlp_desktop_lib::proc::run_capture;
use yt_dlp_desktop_lib::ytdlp::args::{DownloadRequest, Mode};
use yt_dlp_desktop_lib::ytdlp::runner::{fetch_info, run_download};

#[tokio::test]
#[ignore]
async fn live_end_to_end_setup_selftest_and_download() {
    let sandbox = tempfile::tempdir().expect("tempdir");
    std::env::set_var("YTDD_DATA_DIR", sandbox.path());

    let mut settings = Settings::default();
    // 故意在首位放一个失效镜像，验证自动探测/回退 + 官方 SHA-256 校验
    settings.github_proxies.insert(0, "http://127.0.0.1:9/".into());

    let client = build_client(&settings.proxy).expect("http client");
    let cancel = CancelToken::new();
    let emit = |ev: InstallEvent| {
        if ev.stage != "downloading" {
            println!("[install:{}] stage={}", ev.component, ev.stage);
        }
    };
    let ctx = InstallCtx {
        client: &client,
        github_proxies: &settings.github_proxies,
        cancel: &cancel,
        emit: &emit,
        allow_unverified: false,
        opts: Options::default(),
    };

    // 1. 空 tools/ 目录下安装 yt-dlp / ffmpeg / deno，并断言全部通过官方 SHA-256 校验
    let r_yt = install_ytdlp(&ctx).await.expect("install yt-dlp");
    assert!(r_yt.verified, "yt-dlp must be verified against official SHA-256");
    println!("yt-dlp installed from {} (official={})", r_yt.source, r_yt.official_source);

    let r_ff = install_ffmpeg(&ctx).await.expect("install ffmpeg");
    assert!(r_ff.verified, "ffmpeg must be verified against official SHA-256");
    println!("ffmpeg installed from {} (official={})", r_ff.source, r_ff.official_source);

    let r_deno = install_js(&ctx, JsKind::Deno).await.expect("install deno");
    assert!(r_deno.verified, "deno must be verified against official SHA-256");
    println!("deno installed from {} (official={})", r_deno.source, r_deno.official_source);

    let report = scan(&settings).await;
    assert!(report.ytdlp.installed && report.ffmpeg.installed && report.js.installed);

    // 检查本机 Firefox 与 YouTube 登录状态（只读存在性，不读 cookie 值）
    let ff = firefox::status(None);
    println!(
        "Firefox status: installed={}, profiles={}, logged_in={:?}, err={:?}",
        ff.installed,
        ff.profiles.len(),
        ff.logged_in,
        ff.error
    );
    let cookies = cookie_spec(&settings);

    // 2A. 用受管 Deno 做 YouTube 自检（携带 Firefox Cookie，如果本机已登录则应解开 >360p；若未登录且出口 IP 触发人机验证则验证分类器返回 login_required）
    settings.js_runtime = JsRuntimePref::Deno;
    let env_deno = resolve_run_env(&settings).await;
    assert_eq!(env_deno.js.as_ref().unwrap().kind, JsKind::Deno);

    let mut youtube_accessible = false;
    match fetch_info(&env_deno, cookies.as_ref(), SELFTEST_URL).await {
        Ok(info) => {
            println!("Deno YouTube selftest: title='{}', max_height={}p", info.title, info.max_height);
            assert!(info.max_height > 360 && !info.suspicious_n, "Deno must unlock >360p");
            youtube_accessible = true;
        }
        Err(e) if e.code == "login_required" && ff.logged_in != Some(true) => {
            println!("YouTube requires login on current proxy IP (Firefox logged_in={:?}); login_required classification verified.", ff.logged_in);
        }
        Err(e) => panic!("unexpected Deno selftest error: {e:?}"),
    }

    // 2B. 若 YouTube 可访问，再用系统 Node 24 验证一次 >360p 解密
    if youtube_accessible {
        settings.js_runtime = JsRuntimePref::Node;
        let env_node = resolve_run_env(&settings).await;
        if let Some(js) = &env_node.js {
            assert_eq!(js.kind, JsKind::Node);
            let info_node = fetch_info(&env_node, cookies.as_ref(), SELFTEST_URL)
                .await
                .expect("fetch_info with Node");
            println!("Node YouTube selftest: title='{}', max_height={}p", info_node.title, info_node.max_height);
            assert!(info_node.max_height > 360 && !info_node.suspicious_n, "Node must unlock >360p");
        }
    }

    // 3. 真实下载并调用受管 ffmpeg 处理，再用受管 ffprobe 验证输出文件音视频流完整
    let dl_dir = sandbox.path().join("downloads");
    let dl_url = if youtube_accessible {
        "https://www.youtube.com/watch?v=jNQXAC9IVRw"
    } else {
        // 未登录 YouTube 且代理出口触发 bot 验证时，使用公开测试媒体流验证完整下载+ffmpeg转封装链路
        "https://www.w3schools.com/html/mov_bbb.mp4"
    };
    let req = DownloadRequest {
        url: dl_url.into(),
        mode: Mode::Video,
        height: Some(480),
        audio_format: None,
    };
    let pid = AtomicU32::new(0);
    let done = run_download(
        &env_deno,
        if youtube_accessible { cookies.as_ref() } else { None },
        &req,
        &dl_dir,
        &cancel,
        &pid,
        &|_ev| {},
    )
    .await
    .expect("real video download");
    let fp = done.filepath.expect("recorded output filepath");
    println!("Downloaded file: {fp}");
    assert!(std::path::Path::new(&fp).is_file(), "output file must exist");

    // 同时验证音频提取模式（强制调用受管 ffmpeg 转 MP3）
    let req_audio = DownloadRequest {
        url: dl_url.into(),
        mode: Mode::Audio,
        height: None,
        audio_format: Some("mp3".into()),
    };
    let done_audio = run_download(
        &env_deno,
        if youtube_accessible { cookies.as_ref() } else { None },
        &req_audio,
        &dl_dir,
        &cancel,
        &pid,
        &|_ev| {},
    )
    .await
    .expect("real audio extraction via ffmpeg");
    let fp_audio = done_audio.filepath.expect("recorded mp3 filepath");
    println!("Extracted audio file: {fp_audio}");
    assert!(fp_audio.ends_with(".mp3") && std::path::Path::new(&fp_audio).is_file());

    let ffprobe = paths::ffmpeg_dir().join("ffprobe.exe");
    let probe = run_capture(
        &ffprobe,
        &[
            "-v".into(),
            "error".into(),
            "-show_entries".into(),
            "stream=codec_type".into(),
            "-of".into(),
            "csv=p=0".into(),
            fp,
        ],
        &[],
        Duration::from_secs(20),
    )
    .await
    .expect("ffprobe output");
    println!("ffprobe streams:\n{}", probe.stdout);
    assert!(probe.stdout.contains("video"));

    // 4. 显式验证首源失效时自动回退到下一源
    let cands = vec![
        Candidate { url: "http://127.0.0.1:9/SHA2-256SUMS".into(), official: true },
        Candidate {
            url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS".into(),
            official: false,
        },
    ];
    let fallback_dest = sandbox.path().join("fallback_sums.txt");
    let out = yt_dlp_desktop_lib::net::download::fetch_with_fallback(
        &client,
        &cands,
        None,
        &fallback_dest,
        &Options { stall_timeout: Duration::from_secs(10), attempts_per_source: 1 },
        &cancel,
        &|_| {},
    )
    .await
    .expect("fallback download");
    assert!(out.source.contains("github.com") && fallback_dest.is_file());
}

#[tokio::test]
#[ignore]
async fn live_firefox_cookie_refresh_cycle() {
    let was_running = firefox::is_firefox_running().await;
    println!("Firefox was_running before refresh: {was_running}");
    let mode = firefox::refresh_youtube_cookies(None, true, Duration::from_secs(8), &CancelToken::new())
        .await
        .expect("refresh_youtube_cookies");
    println!("Refresh completed with mode={mode:?}");

    if !was_running {
        assert_eq!(mode, firefox::RefreshMode::MinimizedCycle);
        assert!(!firefox::is_firefox_running().await, "Firefox must exit cleanly after minimized refresh");
    }

    let st = firefox::status(None);
    println!("Post-refresh Firefox status: logged_in={:?}, error={:?}", st.logged_in, st.error);
    assert!(st.error.is_none(), "cookies.sqlite must remain unlocked and readable");
}

