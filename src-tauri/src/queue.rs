//! 下载队列：支持常规并发，以及针对 YouTube Cookie 轮换问题的「每批 N 个 + 批前自动用 Firefox 刷新 Cookie + 串行执行 + 失效自动自愈重试 1 次」。

use crate::error::Result;
use crate::net::download::CancelToken;
use crate::ytdlp::args::DownloadRequest;
use crate::ytdlp::errors::ErrorKind;
use crate::ytdlp::progress::Event;
use crate::ytdlp::runner::DlDone;
use serde::Serialize;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Queued,
    /// 本批开始前（或自愈重试前）正在通过 Firefox 打开 YouTube 刷新 Cookie
    RefreshingCookies,
    Running,
    /// 下载完成后的合并 / 转码 / 移动文件
    Processing,
    Done,
    Failed,
    Cancelled,
}

impl TaskState {
    fn is_active(self) -> bool {
        matches!(self, TaskState::RefreshingCookies | TaskState::Running | TaskState::Processing)
    }
    fn is_finished(self) -> bool {
        matches!(self, TaskState::Done | TaskState::Failed | TaskState::Cancelled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BatchPolicy {
    /// 是否启用“分批串行 + 批前 Firefox 刷新 Cookie + 失效自动重试 1 次”
    pub enabled: bool,
    /// 每批下载个数（默认 3）
    pub batch_size: usize,
}

impl Default for BatchPolicy {
    fn default() -> Self {
        Self { enabled: false, batch_size: 3 }
    }
}

#[derive(Debug, Clone)]
pub struct Job {
    pub req: DownloadRequest,
    pub title: Option<String>,
    pub thumbnail: Option<String>,
    /// 展示用的清晰度/格式标签，如 "1080p" / "MP3"
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskView {
    pub id: u64,
    pub url: String,
    pub title: Option<String>,
    pub thumbnail: Option<String>,
    pub label: String,
    pub state: TaskState,
    pub percent: f32,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub speed_bps: Option<u64>,
    pub eta_secs: Option<u64>,
    pub filepath: Option<String>,
    pub error_kind: Option<String>,
    pub error: Option<String>,
    /// 是否已触发过一次“自动刷新 Cookie 并重试”
    pub auto_retried: bool,
}

pub type RunFuture = Pin<Box<dyn Future<Output = Result<DlDone>> + Send>>;
pub type RefreshFuture = Pin<Box<dyn Future<Output = Result<()>> + Send>>;
pub type EventFn = Arc<dyn Fn(Event) + Send + Sync>;
pub type RunFn = Arc<dyn Fn(DownloadRequest, CancelToken, Arc<AtomicU32>, EventFn) -> RunFuture + Send + Sync>;
pub type RefreshFn = Arc<dyn Fn(CancelToken) -> RefreshFuture + Send + Sync>;
pub type SinkFn = Arc<dyn Fn(TaskView) + Send + Sync>;

struct Task {
    view: TaskView,
    req: DownloadRequest,
    cancel: CancelToken,
    pid: Arc<AtomicU32>,
    last_emit: Instant,
}

struct Inner {
    tasks: Vec<Task>,
    next_id: u64,
    max_concurrent: usize,
    policy: BatchPolicy,
    /// 当前批次已消耗的任务配额
    batch_used: usize,
    /// 开启分批策略后是否至少完成过一次刷新
    has_refreshed_once: bool,
    /// 下一个任务启动前是否强制刷新一次 Cookie
    force_refresh: bool,
}

#[derive(Clone)]
pub struct Queue {
    inner: Arc<Mutex<Inner>>,
    run: RunFn,
    refresh: RefreshFn,
    sink: SinkFn,
}

pub fn noop_refresh() -> RefreshFn {
    Arc::new(|_cancel| Box::pin(async { Ok(()) }))
}

impl Queue {
    pub fn new(run: RunFn, sink: SinkFn, max_concurrent: usize) -> Self {
        Self::with_policy(run, noop_refresh(), sink, max_concurrent, BatchPolicy::default())
    }

    pub fn with_policy(
        run: RunFn,
        refresh: RefreshFn,
        sink: SinkFn,
        max_concurrent: usize,
        policy: BatchPolicy,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                tasks: vec![],
                next_id: 1,
                max_concurrent: max_concurrent.clamp(1, 6),
                policy: BatchPolicy { enabled: policy.enabled, batch_size: policy.batch_size.clamp(1, 10) },
                batch_used: 0,
                has_refreshed_once: false,
                force_refresh: false,
            })),
            run,
            refresh,
            sink,
        }
    }

    pub fn set_concurrency(&self, n: usize) {
        self.inner.lock().unwrap().max_concurrent = n.clamp(1, 6);
        self.pump();
    }

    pub fn set_policy(&self, policy: BatchPolicy) {
        {
            let mut g = self.inner.lock().unwrap();
            let normalized = BatchPolicy { enabled: policy.enabled, batch_size: policy.batch_size.clamp(1, 10) };
            if !g.policy.enabled && normalized.enabled {
                g.has_refreshed_once = false;
                g.batch_used = 0;
            }
            g.policy = normalized;
        }
        self.pump();
    }

    /// 手动刷新完 Cookie 后可重置当前批次配额。
    pub fn mark_refreshed_now(&self) {
        let mut g = self.inner.lock().unwrap();
        g.has_refreshed_once = true;
        g.force_refresh = false;
        g.batch_used = 0;
    }

    pub fn list(&self) -> Vec<TaskView> {
        self.inner.lock().unwrap().tasks.iter().map(|t| t.view.clone()).collect()
    }

    pub fn enqueue(&self, job: Job) -> u64 {
        self.enqueue_many(vec![job])[0]
    }

    pub fn enqueue_many(&self, jobs: Vec<Job>) -> Vec<u64> {
        let mut ids = Vec::with_capacity(jobs.len());
        let mut views = Vec::with_capacity(jobs.len());
        {
            let mut g = self.inner.lock().unwrap();
            for job in jobs {
                let id = g.next_id;
                g.next_id += 1;
                let view = TaskView {
                    id,
                    url: job.req.url.clone(),
                    title: job.title,
                    thumbnail: job.thumbnail,
                    label: job.label,
                    state: TaskState::Queued,
                    percent: 0.0,
                    downloaded: 0,
                    total: None,
                    speed_bps: None,
                    eta_secs: None,
                    filepath: None,
                    error_kind: None,
                    error: None,
                    auto_retried: false,
                };
                g.tasks.push(Task {
                    view: view.clone(),
                    req: job.req,
                    cancel: CancelToken::new(),
                    pid: Arc::new(AtomicU32::new(0)),
                    last_emit: Instant::now() - Duration::from_secs(1),
                });
                ids.push(id);
                views.push(view);
            }
        }
        for v in views {
            (self.sink)(v);
        }
        self.pump();
        ids
    }

    pub fn cancel(&self, id: u64) {
        let mut emit = None;
        {
            let mut g = self.inner.lock().unwrap();
            if let Some(t) = g.tasks.iter_mut().find(|t| t.view.id == id) {
                match t.view.state {
                    TaskState::Queued => {
                        t.view.state = TaskState::Cancelled;
                        emit = Some(t.view.clone());
                    }
                    s if s.is_active() => t.cancel.cancel(),
                    _ => {}
                }
            }
        }
        if let Some(v) = emit {
            (self.sink)(v);
        }
    }

    pub fn retry(&self, id: u64) {
        let mut emit = None;
        {
            let mut g = self.inner.lock().unwrap();
            if let Some(t) = g.tasks.iter_mut().find(|t| t.view.id == id) {
                if matches!(t.view.state, TaskState::Failed | TaskState::Cancelled) {
                    t.view.state = TaskState::Queued;
                    t.view.percent = 0.0;
                    t.view.downloaded = 0;
                    t.view.total = None;
                    t.view.speed_bps = None;
                    t.view.eta_secs = None;
                    t.view.error = None;
                    t.view.error_kind = None;
                    t.view.auto_retried = false;
                    t.cancel = CancelToken::new();
                    t.pid.store(0, Ordering::SeqCst);
                    emit = Some(t.view.clone());
                }
            }
        }
        if let Some(v) = emit {
            (self.sink)(v);
            self.pump();
        }
    }

    pub fn remove(&self, id: u64) -> bool {
        let mut g = self.inner.lock().unwrap();
        let before = g.tasks.len();
        g.tasks.retain(|t| !(t.view.id == id && t.view.state.is_finished()));
        g.tasks.len() != before
    }

    pub fn clear_finished(&self) {
        self.inner.lock().unwrap().tasks.retain(|t| !t.view.state.is_finished());
    }

    fn update(&self, id: u64, f: impl FnOnce(&mut TaskView), force_emit: bool) {
        let mut emit = None;
        {
            let mut g = self.inner.lock().unwrap();
            if let Some(t) = g.tasks.iter_mut().find(|t| t.view.id == id) {
                f(&mut t.view);
                if force_emit || t.last_emit.elapsed() >= Duration::from_millis(150) {
                    t.last_emit = Instant::now();
                    emit = Some(t.view.clone());
                }
            }
        }
        if let Some(v) = emit {
            (self.sink)(v);
        }
    }

    fn apply_event(&self, id: u64, ev: Event) {
        match ev {
            Event::Download { status, downloaded, total, speed_bps, eta_secs } => {
                let finished = status == "finished";
                self.update(
                    id,
                    |v| {
                        if v.state.is_active() && v.state != TaskState::Processing {
                            v.state = TaskState::Running;
                        }
                        v.downloaded = downloaded;
                        v.total = total;
                        v.speed_bps = speed_bps;
                        v.eta_secs = eta_secs;
                        if let Some(t) = total.filter(|t| *t > 0) {
                            v.percent = ((downloaded as f64 / t as f64) * 100.0).min(100.0) as f32;
                        }
                    },
                    finished,
                );
            }
            Event::PostProcess { status, .. } => {
                if status == "started" {
                    self.update(
                        id,
                        |v| {
                            if v.state.is_active() {
                                v.state = TaskState::Processing;
                                v.speed_bps = None;
                                v.eta_secs = None;
                            }
                        },
                        true,
                    );
                }
            }
            Event::Log(_) => {}
        }
    }

    /// 调度排队任务：开启分批护航时强制串行（并发=1），并在每批第 1 个任务启动前执行 Firefox Cookie 刷新。
    fn pump(&self) {
        loop {
            let started = {
                let mut g = self.inner.lock().unwrap();
                let cap = if g.policy.enabled { 1 } else { g.max_concurrent };
                let running = g.tasks.iter().filter(|t| t.view.state.is_active()).count();
                if running >= cap {
                    return;
                }
                let need_refresh = g.policy.enabled
                    && (!g.has_refreshed_once || g.force_refresh || g.batch_used >= g.policy.batch_size.max(1));
                let policy_enabled = g.policy.enabled;

                let picked = {
                    let Some(t) = g.tasks.iter_mut().find(|t| t.view.state == TaskState::Queued) else { return };
                    t.view.state = if need_refresh { TaskState::RefreshingCookies } else { TaskState::Running };
                    (t.view.id, t.req.clone(), t.cancel.clone(), t.pid.clone(), t.view.clone(), need_refresh)
                };
                if !need_refresh && policy_enabled {
                    g.batch_used += 1;
                }
                picked
            };
            let (id, req, cancel, pid, view, need_refresh) = started;
            (self.sink)(view);

            let q = self.clone();
            let run = self.run.clone();
            let refresh = self.refresh.clone();
            // 注意：不能用 tokio::spawn —— Tauri 的同步命令不在 tokio 运行时上下文里，会 panic（发布版即闪退）。
            tauri::async_runtime::spawn(async move {
                if need_refresh {
                    match refresh(cancel.clone()).await {
                        Ok(()) => {
                            let mut run_view = None;
                            {
                                let mut g = q.inner.lock().unwrap();
                                g.has_refreshed_once = true;
                                g.force_refresh = false;
                                g.batch_used = 1;
                                if let Some(t) = g.tasks.iter_mut().find(|t| t.view.id == id) {
                                    t.view.state = TaskState::Running;
                                    t.last_emit = Instant::now();
                                    run_view = Some(t.view.clone());
                                }
                            }
                            if let Some(v) = run_view {
                                (q.sink)(v);
                            }
                        }
                        Err(e) => {
                            q.update(
                                id,
                                |v| {
                                    if e.is_cancelled() {
                                        v.state = TaskState::Cancelled;
                                    } else {
                                        v.state = TaskState::Failed;
                                        v.error_kind = Some(e.code);
                                        v.error = Some(e.message);
                                    }
                                },
                                true,
                            );
                            q.pump();
                            return;
                        }
                    }
                }

                let q2 = q.clone();
                let on_event: EventFn = Arc::new(move |ev| q2.apply_event(id, ev));
                let res = run(req, cancel.clone(), pid, on_event).await;

                // 检查是否满足“Cookie 轮换失效 / 403 / 机器人验证”的自动刷新重试 1 次条件
                if let Err(ref e) = res {
                    let mut auto_requeued = None;
                    {
                        let mut g = q.inner.lock().unwrap();
                        let policy_enabled = g.policy.enabled;
                        if !e.is_cancelled() && policy_enabled && ErrorKind::should_refresh_cookies_code(&e.code) {
                            if let Some(t) = g.tasks.iter_mut().find(|t| t.view.id == id) {
                                if !t.view.auto_retried {
                                    t.view.auto_retried = true;
                                    t.view.state = TaskState::Queued;
                                    t.view.percent = 0.0;
                                    t.view.downloaded = 0;
                                    t.view.total = None;
                                    t.view.speed_bps = None;
                                    t.view.eta_secs = None;
                                    t.view.error = None;
                                    t.view.error_kind = None;
                                    t.cancel = CancelToken::new();
                                    t.pid.store(0, Ordering::SeqCst);
                                    auto_requeued = Some(t.view.clone());
                                }
                            }
                            if auto_requeued.is_some() {
                                g.force_refresh = true;
                            }
                        }
                    }
                    if let Some(v) = auto_requeued {
                        (q.sink)(v);
                        q.pump();
                        return;
                    }
                }

                q.update(
                    id,
                    |v| {
                        v.speed_bps = None;
                        v.eta_secs = None;
                        match res {
                            Ok(done) => {
                                v.state = TaskState::Done;
                                v.percent = 100.0;
                                v.filepath = done.filepath;
                            }
                            Err(e) if e.is_cancelled() => v.state = TaskState::Cancelled,
                            Err(e) => {
                                v.state = TaskState::Failed;
                                v.error_kind = Some(e.code);
                                v.error = Some(e.message);
                            }
                        }
                    },
                    true,
                );
                q.pump();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AppError;
    use crate::ytdlp::args::Mode;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    fn job(url: &str) -> Job {
        Job {
            req: DownloadRequest { url: url.into(), mode: Mode::Video, height: None, audio_format: None },
            title: Some(url.into()),
            thumbnail: None,
            label: "best".into(),
        }
    }

    struct Harness {
        q: Queue,
        events: Arc<Mutex<Vec<TaskView>>>,
        open: Arc<AtomicBool>,
        peak: Arc<AtomicUsize>,
        refreshes: Arc<AtomicUsize>,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Harness {
        fn open_gate(&self) {
            self.open.store(true, Ordering::SeqCst);
        }
    }

    fn harness_with_policy(max: usize, policy: BatchPolicy) -> Harness {
        let events: Arc<Mutex<Vec<TaskView>>> = Arc::default();
        let open = Arc::new(AtomicBool::new(false));
        let cur = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let refreshes = Arc::new(AtomicUsize::new(0));
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let flaky_seen = Arc::new(AtomicUsize::new(0));

        let (g2, c2, p2, l2, f2) = (open.clone(), cur.clone(), peak.clone(), log.clone(), flaky_seen.clone());
        let run: RunFn = Arc::new(move |req, cancel, _pid, on_event| {
            let (g, c, p, l, fl) = (g2.clone(), c2.clone(), p2.clone(), l2.clone(), f2.clone());
            Box::pin(async move {
                let now = c.fetch_add(1, Ordering::SeqCst) + 1;
                p.fetch_max(now, Ordering::SeqCst);
                l.lock().unwrap().push(format!("run:{}", req.url));
                let res = async {
                    on_event(Event::Download {
                        status: "downloading".into(),
                        downloaded: 50,
                        total: Some(100),
                        speed_bps: Some(10),
                        eta_secs: Some(1),
                    });
                    if req.url.contains("gate") {
                        while !g.load(Ordering::SeqCst) {
                            if cancel.is_cancelled() {
                                return Err(AppError::cancelled());
                            }
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                    }
                    if req.url.contains("rotate_once") && fl.fetch_add(1, Ordering::SeqCst) == 0 {
                        return Err(AppError::new("cookie_expired", "cookies rotated"));
                    }
                    if req.url.contains("always_403") {
                        return Err(AppError::new("forbidden_403", "HTTP Error 403"));
                    }
                    if req.url.contains("fail") {
                        return Err(AppError::new("network", "boom"));
                    }
                    on_event(Event::PostProcess { processor: "Merger".into(), status: "started".into(), filepath: None });
                    Ok(DlDone { filepath: Some(format!("C:\\out\\{}.mp4", req.url.len())) })
                }
                .await;
                c.fetch_sub(1, Ordering::SeqCst);
                res
            })
        });

        let r2 = refreshes.clone();
        let l3 = log.clone();
        let refresh: RefreshFn = Arc::new(move |cancel| {
            let r = r2.clone();
            let l = l3.clone();
            Box::pin(async move {
                if cancel.is_cancelled() {
                    return Err(AppError::cancelled());
                }
                r.fetch_add(1, Ordering::SeqCst);
                l.lock().unwrap().push("refresh".into());
                tokio::time::sleep(Duration::from_millis(15)).await;
                Ok(())
            })
        });

        let ev2 = events.clone();
        let sink: SinkFn = Arc::new(move |v| ev2.lock().unwrap().push(v));
        Harness {
            q: Queue::with_policy(run, refresh, sink, max, policy),
            events,
            open,
            peak,
            refreshes,
            log,
        }
    }

    fn harness(max: usize) -> Harness {
        harness_with_policy(max, BatchPolicy::default())
    }

    async fn wait_state(q: &Queue, id: u64, s: TaskState) -> TaskView {
        for _ in 0..300 {
            if let Some(v) = q.list().into_iter().find(|v| v.id == id) {
                if v.state == s {
                    return v;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("task {id} never reached {s:?}; now: {:?}", q.list());
    }

    /// 回归测试：Tauri 的同步命令（enqueue_batch / queue_retry / set_settings）运行在
    /// **没有 tokio 运行时上下文**的线程里，入队不能因此 panic（发布版 panic=abort 会直接闪退）。
    #[test]
    fn enqueue_from_plain_thread_without_tokio_context_does_not_panic() {
        let h = harness(2);
        let q = h.q.clone();
        let id = std::thread::spawn(move || q.enqueue(job("https://a/ok")))
            .join()
            .expect("enqueue must not panic outside a tokio runtime");
        // 任务应能在 Tauri 自带的异步运行时上跑完
        for _ in 0..300 {
            if h.q.list().iter().any(|v| v.id == id && v.state == TaskState::Done) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("task never completed: {:?}", h.q.list());
    }

    #[tokio::test]
    async fn runs_to_done_and_records_file() {
        let h = harness(2);
        let id = h.q.enqueue(job("https://a/ok"));
        let v = wait_state(&h.q, id, TaskState::Done).await;
        assert_eq!(v.percent, 100.0);
        assert!(v.filepath.unwrap().ends_with(".mp4"));
        let states: Vec<TaskState> = h.events.lock().unwrap().iter().filter(|e| e.id == id).map(|e| e.state).collect();
        assert!(states.contains(&TaskState::Running) && states.contains(&TaskState::Processing));
        assert_eq!(*states.last().unwrap(), TaskState::Done);
    }

    #[tokio::test]
    async fn respects_concurrency_limit() {
        let h = harness(2);
        let ids: Vec<u64> = (0..4).map(|i| h.q.enqueue(job(&format!("https://a/gate{i}")))).collect();
        tokio::time::sleep(Duration::from_millis(150)).await;
        let active = h.q.list().iter().filter(|v| v.state.is_active()).count();
        assert_eq!(active, 2);
        assert_eq!(h.q.list().iter().filter(|v| v.state == TaskState::Queued).count(), 2);
        h.open_gate();
        for id in ids {
            wait_state(&h.q, id, TaskState::Done).await;
        }
        assert!(h.peak.load(Ordering::SeqCst) <= 2);
    }

    #[tokio::test]
    async fn batches_of_three_refresh_before_each_batch_and_run_serially() {
        let h = harness_with_policy(4, BatchPolicy { enabled: true, batch_size: 3 });
        let jobs: Vec<Job> = (1..=7).map(|i| job(&format!("https://youtu.be/v{i}"))).collect();
        let ids = h.q.enqueue_many(jobs);
        for id in ids {
            wait_state(&h.q, id, TaskState::Done).await;
        }
        // 7 个任务按每批 3 个 => 在第 1、4、7 个开始前各刷新 1 次，共 3 次；且强制串行（peak == 1）
        assert_eq!(h.refreshes.load(Ordering::SeqCst), 3);
        assert_eq!(h.peak.load(Ordering::SeqCst), 1);
        let seq = h.log.lock().unwrap().clone();
        assert_eq!(
            seq,
            vec![
                "refresh",
                "run:https://youtu.be/v1",
                "run:https://youtu.be/v2",
                "run:https://youtu.be/v3",
                "refresh",
                "run:https://youtu.be/v4",
                "run:https://youtu.be/v5",
                "run:https://youtu.be/v6",
                "refresh",
                "run:https://youtu.be/v7",
            ]
        );
    }

    #[tokio::test]
    async fn auto_refreshes_and_retries_once_on_cookie_rotation_or_403() {
        let h = harness_with_policy(2, BatchPolicy { enabled: true, batch_size: 3 });
        // 情况 A：首次报 cookie_expired，自动刷新 1 次并重跑成功
        let ok_id = h.q.enqueue(job("https://youtu.be/rotate_once"));
        let v = wait_state(&h.q, ok_id, TaskState::Done).await;
        assert!(v.auto_retried);
        assert_eq!(h.refreshes.load(Ordering::SeqCst), 2); // 批前 1 次 + 失效自愈 1 次

        // 情况 B：持续报 403，最多自动刷新重试 1 次后停在 Failed，绝不死循环
        let bad_id = h.q.enqueue(job("https://youtu.be/always_403"));
        let v = wait_state(&h.q, bad_id, TaskState::Failed).await;
        assert!(v.auto_retried);
        assert_eq!(v.error_kind.as_deref(), Some("forbidden_403"));
        assert_eq!(h.refreshes.load(Ordering::SeqCst), 3); // 仅在重跑前多刷 1 次
    }

    #[tokio::test]
    async fn failure_is_recorded_and_retry_requeues() {
        let h = harness(1);
        let id = h.q.enqueue(job("https://a/fail"));
        let v = wait_state(&h.q, id, TaskState::Failed).await;
        assert_eq!(v.error_kind.as_deref(), Some("network"));
        assert_eq!(v.error.as_deref(), Some("boom"));
        h.q.retry(id);
        let v = wait_state(&h.q, id, TaskState::Failed).await;
        assert!(v.error.is_some());
        let runs = h.events.lock().unwrap().iter().filter(|e| e.id == id && e.state == TaskState::Failed).count();
        assert!(runs >= 2);
    }

    #[tokio::test]
    async fn cancel_running_and_queued() {
        let h = harness(1);
        let a = h.q.enqueue(job("https://a/gate-a"));
        let b = h.q.enqueue(job("https://a/gate-b"));
        wait_state(&h.q, a, TaskState::Running).await;
        h.q.cancel(b);
        assert_eq!(h.q.list().iter().find(|v| v.id == b).unwrap().state, TaskState::Cancelled);
        h.q.cancel(a);
        wait_state(&h.q, a, TaskState::Cancelled).await;
        h.q.retry(b);
        wait_state(&h.q, b, TaskState::Running).await;
        h.open_gate();
        wait_state(&h.q, b, TaskState::Done).await;
    }

    #[tokio::test]
    async fn remove_and_clear_only_touch_finished() {
        let h = harness(1);
        let a = h.q.enqueue(job("https://a/gate-x"));
        let b = h.q.enqueue(job("https://a/ok"));
        wait_state(&h.q, a, TaskState::Running).await;
        assert!(!h.q.remove(a), "running task must not be removable");
        assert!(!h.q.remove(b), "queued task must not be removable");
        h.open_gate();
        wait_state(&h.q, a, TaskState::Done).await;
        wait_state(&h.q, b, TaskState::Done).await;
        h.q.clear_finished();
        assert!(h.q.list().is_empty());
    }

    #[tokio::test]
    async fn raising_concurrency_starts_waiting_tasks() {
        let h = harness(1);
        let a = h.q.enqueue(job("https://a/gate-1"));
        let b = h.q.enqueue(job("https://a/gate-2"));
        wait_state(&h.q, a, TaskState::Running).await;
        assert_eq!(h.q.list().iter().find(|v| v.id == b).unwrap().state, TaskState::Queued);
        h.q.set_concurrency(2);
        wait_state(&h.q, b, TaskState::Running).await;
        h.open_gate();
        wait_state(&h.q, a, TaskState::Done).await;
        wait_state(&h.q, b, TaskState::Done).await;
    }
}
