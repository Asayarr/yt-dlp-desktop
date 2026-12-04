use crate::config::Settings;
use crate::env::install::{import_local_path, install_ffmpeg, install_js, install_ytdlp, InstallResult};
use crate::env::installer::{InstallCtx, InstallEvent};
use crate::env::jsruntime::JsKind;
use crate::env::{resolve_run_env, EnvReport};
use crate::error::{AppError, Result};
use crate::firefox::{self, FirefoxStatus, RefreshMode};
use crate::net::download::{CancelToken, Options};
use crate::net::mirrors::{expand_candidates, probe_all, MirrorTable, ProbeResult};
use crate::net::proxy::build_client;
use crate::queue::{BatchPolicy, Job, Queue, RefreshFn, RunFn, SinkFn, TaskView};
use crate::ytdlp::args::{CookieSpec, DownloadRequest, Mode};
use crate::ytdlp::info::{InfoResult, PlaylistResult};
use crate::ytdlp::runner::{fetch_info, fetch_playlist, run_download};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// 环境自检用的固定短视频（Blender 基金会官方的 Sintel 预告片，有 1080p+ 格式）。
pub const SELFTEST_URL: &str = "https://www.youtube.com/watch?v=eRsGyueVLvQ";

pub struct AppState {
    pub queue: Queue,
    pub installs: Mutex<HashMap<String, CancelToken>>,
}

/// 构建真实运行器：每次运行时重新读取设置并解析环境。
fn real_run_fn() -> RunFn {
    Arc::new(|req, cancel, pid, on_event| {
        Box::pin(async move {
            let settings = Settings::load();
            let env = resolve_run_env(&settings).await;
            let cookies = cookie_spec(&settings);
            run_download(&env, cookies.as_ref(), &req, &settings.effective_download_dir(), &cancel, &pid, &*on_event).await
        })
    })
}

pub fn batch_policy_for(settings: &Settings) -> BatchPolicy {
    BatchPolicy {
        enabled: settings.use_cookies && settings.cookie_batch_refresh && firefox::find_firefox_exe().is_some(),
        batch_size: settings.cookie_batch_size as usize,
    }
}

fn is_default_firefox_profile(settings: &Settings) -> bool {
    let profiles = firefox::list_profiles();
    match settings.firefox_profile.as_deref() {
        None => true,
        Some(sel) => profiles.first().map(|p| p.path == sel).unwrap_or(false),
    }
}

fn real_refresh_fn() -> RefreshFn {
    Arc::new(|cancel| {
        Box::pin(async move {
            let settings = Settings::load();
            let is_default = is_default_firefox_profile(&settings);
            let wait = Duration::from_secs(settings.cookie_refresh_wait_secs as u64);
            firefox::refresh_youtube_cookies(settings.firefox_profile.as_deref(), is_default, wait, &cancel)
                .await
                .map(|_| ())
        })
    })
}

pub fn build_state(app: &AppHandle) -> AppState {
    let handle = app.clone();
    let sink: SinkFn = Arc::new(move |v: TaskView| {
        let _ = handle.emit("queue-update", v);
    });
    let settings = Settings::load();
    let queue = Queue::with_policy(
        real_run_fn(),
        real_refresh_fn(),
        sink,
        settings.concurrency as usize,
        batch_policy_for(&settings),
    );
    AppState { queue, installs: Mutex::new(HashMap::new()) }
}

/// 根据设置决定是否带 Firefox cookie。
pub fn cookie_spec(settings: &Settings) -> Option<CookieSpec> {
    if !settings.use_cookies || firefox::find_firefox_exe().is_none() {
        return None;
    }
    let profiles = firefox::list_profiles();
    let profile = firefox::pick_profile(settings.firefox_profile.as_deref(), &profiles);
    profile.map(|p| CookieSpec { profile: Some(p) })
}

// ---------- 设置 ----------

#[tauri::command]
pub fn get_settings() -> Settings {
    Settings::load()
}

#[tauri::command]
pub fn set_settings(state: State<'_, AppState>, settings: Settings) -> Result<Settings> {
    let s = settings.sanitize();
    s.save()?;
    state.queue.set_concurrency(s.concurrency as usize);
    state.queue.set_policy(batch_policy_for(&s));
    Ok(s)
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog().file().blocking_pick_folder().map(|p| p.to_string())
    })
    .await
    .ok()
    .flatten()
}

// ---------- 环境 ----------

#[tauri::command]
pub async fn env_scan() -> EnvReport {
    crate::env::scan(&Settings::load()).await
}

#[tauri::command]
pub async fn env_install(
    app: AppHandle,
    state: State<'_, AppState>,
    component: String,
    allow_unverified: bool,
    js_kind: Option<String>,
) -> Result<InstallResult> {
    let settings = Settings::load();
    let client = build_client(&settings.proxy)?;
    let cancel = CancelToken::new();
    state.installs.lock().unwrap().insert(component.clone(), cancel.clone());

    let handle = app.clone();
    let emit = move |e: InstallEvent| {
        let _ = handle.emit("env-progress", e);
    };
    let ctx = InstallCtx {
        client: &client,
        github_proxies: &settings.github_proxies,
        cancel: &cancel,
        emit: &emit,
        allow_unverified,
        opts: Options::default(),
    };
    let res = match component.as_str() {
        "ytdlp" => install_ytdlp(&ctx).await,
        "ffmpeg" => install_ffmpeg(&ctx).await,
        "jsruntime" => {
            let kind = if js_kind.as_deref() == Some("node") { JsKind::Node } else { JsKind::Deno };
            install_js(&ctx, kind).await
        }
        other => Err(AppError::new("unknown_component", format!("unknown component: {other}"))),
    };
    state.installs.lock().unwrap().remove(&component);
    res
}

#[tauri::command]
pub fn env_cancel_install(state: State<'_, AppState>, component: String) {
    if let Some(c) = state.installs.lock().unwrap().get(&component) {
        c.cancel();
    }
}

/// 弹出文件选择框，从本地已下载的 `.zip` 或 `.exe` 导入安装组件（若用户取消选择则返回 Ok(None)）。
#[tauri::command]
pub async fn env_import_local(app: AppHandle, component: String) -> Result<Option<InstallResult>> {
    let comp = component.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut dlg = app.dialog().file();
        dlg = match comp.as_str() {
            "ytdlp" => dlg.add_filter("yt-dlp.exe", &["exe"]),
            _ => dlg.add_filter("Archive or Executable (.zip, .exe)", &["zip", "exe"]),
        };
        dlg.blocking_pick_file().and_then(|f| f.into_path().ok())
    })
    .await
    .map_err(|e| AppError::new("join", e.to_string()))?;

    let Some(path) = picked else { return Ok(None) };
    import_local_path(&component, &path).await.map(Some)
}

#[derive(Serialize)]
pub struct MirrorGroup {
    pub component: String,
    pub results: Vec<ProbeResult>,
}

/// 测试所有镜像的可达性与延迟（设置页“测试镜像”按钮）。
#[tauri::command]
pub async fn mirrors_test() -> Result<Vec<MirrorGroup>> {
    let settings = Settings::load();
    let client = build_client(&settings.proxy)?;
    let table = MirrorTable::builtin();
    let groups: [(&str, &Vec<crate::net::mirrors::Variant>); 4] =
        [("ytdlp", &table.ytdlp), ("ffmpeg", &table.ffmpeg), ("deno", &table.deno), ("node", &table.node)];
    let mut out = Vec::new();
    for (name, variants) in groups {
        let mut cands = Vec::new();
        for v in variants {
            for c in expand_candidates(&v.urls, &v.extra_urls, &settings.github_proxies, None) {
                if !cands.iter().any(|x: &crate::net::mirrors::Candidate| x.url == c.url) {
                    cands.push(c);
                }
            }
        }
        let results = probe_all(&client, &cands, Duration::from_secs(6)).await;
        out.push(MirrorGroup { component: name.into(), results });
    }
    Ok(out)
}

#[derive(Serialize)]
pub struct UpdateInfo {
    pub current: Option<String>,
    pub latest: Option<String>,
    pub has_update: bool,
}

/// 检查 yt-dlp 是否有新版：优先看 `releases/latest` 的重定向，失败再查 API。
#[tauri::command]
pub async fn ytdlp_check_update() -> Result<UpdateInfo> {
    let settings = Settings::load();
    let current = crate::env::ytdlp::detect().await.version;
    let latest = latest_ytdlp_tag(&settings).await;
    let has_update = match (&current, &latest) {
        (Some(c), Some(l)) => c.trim() != l.trim_start_matches('v'),
        _ => false,
    };
    Ok(UpdateInfo { current, latest, has_update })
}

async fn latest_ytdlp_tag(settings: &Settings) -> Option<String> {
    let proxy = crate::net::proxy::effective_proxy_url(&settings.proxy);
    let mut b = reqwest::Client::builder()
        .user_agent("yt-dlp-desktop")
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .no_proxy();
    if let Some(p) = proxy {
        b = b.proxy(reqwest::Proxy::all(p).ok()?);
    }
    let c = b.build().ok()?;
    if let Ok(r) = c.get("https://github.com/yt-dlp/yt-dlp/releases/latest").send().await {
        if let Some(loc) = r.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()) {
            if let Some(t) = crate::env::resolve::parse_location_tag(loc) {
                return Some(t);
            }
        }
    }
    let r = c.get("https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest").send().await.ok()?;
    let v: serde_json::Value = r.json().await.ok()?;
    v.get("tag_name")?.as_str().map(|s| s.to_string())
}

#[derive(Serialize)]
pub struct SelfTestResult {
    pub ok: bool,
    pub max_height: u32,
    pub title: Option<String>,
    /// 失败原因分类（与下载错误同一套）
    pub error_kind: Option<String>,
    pub error: Option<String>,
    pub js: Option<String>,
}

/// 环境自检：对固定视频做一次解析，必须出现 >360p 的视频格式才算通过（证明 n 挑战真的被解开）。
#[tauri::command]
pub async fn env_selftest() -> SelfTestResult {
    let settings = Settings::load();
    let env = resolve_run_env(&settings).await;
    let js = env.js.as_ref().map(|j| format!("{} {}", j.kind.as_str(), j.version));
    let cookies = cookie_spec(&settings);
    match fetch_info(&env, cookies.as_ref(), SELFTEST_URL).await {
        Ok(info) => {
            let ok = info.max_height > 360 && !info.suspicious_n;
            SelfTestResult {
                ok,
                max_height: info.max_height,
                title: Some(info.title),
                error_kind: (!ok).then(|| "n_challenge".to_string()),
                error: None,
                js,
            }
        }
        Err(e) => SelfTestResult { ok: false, max_height: 0, title: None, error_kind: Some(e.code), error: Some(e.message), js },
    }
}

// ---------- Firefox ----------

#[tauri::command]
pub async fn firefox_status() -> FirefoxStatus {
    let sel = Settings::load().firefox_profile;
    tauri::async_runtime::spawn_blocking(move || firefox::status(sel.as_deref()))
        .await
        .unwrap_or(FirefoxStatus {
            installed: false,
            exe: None,
            profiles: vec![],
            selected_profile: None,
            logged_in: None,
            error: Some("internal".into()),
        })
}

#[tauri::command]
pub fn firefox_open_login() -> Result<()> {
    let settings = Settings::load();
    let is_default = is_default_firefox_profile(&settings);
    firefox::open_login(settings.firefox_profile.as_deref(), is_default)
}

#[tauri::command]
pub async fn firefox_refresh_cookies(state: State<'_, AppState>) -> Result<RefreshMode> {
    let settings = Settings::load();
    let is_default = is_default_firefox_profile(&settings);
    let wait = Duration::from_secs(settings.cookie_refresh_wait_secs as u64);
    let mode = firefox::refresh_youtube_cookies(
        settings.firefox_profile.as_deref(),
        is_default,
        wait,
        &CancelToken::new(),
    )
    .await?;
    state.queue.mark_refreshed_now();
    Ok(mode)
}

// ---------- 解析 & 下载 ----------

#[tauri::command]
pub async fn parse_url(url: String) -> Result<InfoResult> {
    let settings = Settings::load();
    let env = resolve_run_env(&settings).await;
    let cookies = cookie_spec(&settings);
    fetch_info(&env, cookies.as_ref(), &url).await
}

#[tauri::command]
pub async fn parse_playlist(url: String) -> Result<PlaylistResult> {
    let settings = Settings::load();
    let env = resolve_run_env(&settings).await;
    let cookies = cookie_spec(&settings);
    fetch_playlist(&env, cookies.as_ref(), &url).await
}

#[derive(Deserialize)]
pub struct EnqueueArgs {
    pub url: String,
    pub mode: Mode,
    pub height: Option<u32>,
    pub audio_format: Option<String>,
    pub title: Option<String>,
    pub thumbnail: Option<String>,
    pub label: String,
}

#[tauri::command]
pub fn enqueue_download(state: State<'_, AppState>, args: EnqueueArgs) -> Result<u64> {
    let url = crate::ytdlp::args::validate_url(&args.url)?;
    let req = DownloadRequest { url, mode: args.mode, height: args.height, audio_format: args.audio_format };
    Ok(state.queue.enqueue(Job { req, title: args.title, thumbnail: args.thumbnail, label: args.label }))
}

#[tauri::command]
pub fn enqueue_batch(state: State<'_, AppState>, items: Vec<EnqueueArgs>) -> Result<Vec<u64>> {
    if items.is_empty() {
        return Err(AppError::new("bad_url", "no URLs provided"));
    }
    let mut jobs = Vec::with_capacity(items.len());
    for a in items {
        let url = crate::ytdlp::args::validate_url(&a.url)?;
        let req = DownloadRequest { url, mode: a.mode, height: a.height, audio_format: a.audio_format };
        jobs.push(Job { req, title: a.title, thumbnail: a.thumbnail, label: a.label });
    }
    Ok(state.queue.enqueue_many(jobs))
}

#[tauri::command]
pub fn queue_list(state: State<'_, AppState>) -> Vec<TaskView> {
    state.queue.list()
}
#[tauri::command]
pub fn queue_cancel(state: State<'_, AppState>, id: u64) {
    state.queue.cancel(id)
}
#[tauri::command]
pub fn queue_retry(state: State<'_, AppState>, id: u64) {
    state.queue.retry(id)
}
#[tauri::command]
pub fn queue_remove(state: State<'_, AppState>, id: u64) -> bool {
    state.queue.remove(id)
}
#[tauri::command]
pub fn queue_clear_finished(state: State<'_, AppState>) {
    state.queue.clear_finished()
}

// 只接受任务 id / 固定目录，不让前端传任意路径去打开。

#[tauri::command]
pub fn reveal_download(app: AppHandle, state: State<'_, AppState>, id: u64) -> Result<()> {
    let fp = state
        .queue
        .list()
        .into_iter()
        .find(|t| t.id == id)
        .and_then(|t| t.filepath)
        .ok_or_else(|| AppError::new("no_file", "no output file recorded"))?;
    app.opener().reveal_item_in_dir(&fp).map_err(|e| AppError::new("open", e.to_string()))
}

#[tauri::command]
pub fn open_download(app: AppHandle, state: State<'_, AppState>, id: u64) -> Result<()> {
    let fp = state
        .queue
        .list()
        .into_iter()
        .find(|t| t.id == id)
        .and_then(|t| t.filepath)
        .ok_or_else(|| AppError::new("no_file", "no output file recorded"))?;
    app.opener().open_path(&fp, None::<&str>).map_err(|e| AppError::new("open", e.to_string()))
}

#[tauri::command]
pub fn open_download_dir(app: AppHandle) -> Result<()> {
    let dir = Settings::load().effective_download_dir();
    std::fs::create_dir_all(&dir)?;
    app.opener()
        .open_path(dir.to_string_lossy().as_ref(), None::<&str>)
        .map_err(|e| AppError::new("open", e.to_string()))
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> Result<()> {
    // 只允许 http/https，防止被滥用来打开本地程序
    let u = crate::ytdlp::args::validate_url(&url)?;
    app.opener().open_url(u, None::<&str>).map_err(|e| AppError::new("open", e.to_string()))
}
