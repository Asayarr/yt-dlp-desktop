//! 下载队列：并发数可配、取消、失败重试、清理。运行器通过 `RunFn` 注入，便于在测试里替换。

use crate::error::Result;
use crate::net::download::CancelToken;
use crate::ytdlp::args::DownloadRequest;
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
    Running,
    /// 下载完成后的合并 / 转码 / 移动文件
    Processing,
    Done,
    Failed,
    Cancelled,
}

impl TaskState {
    fn is_active(self) -> bool {
        matches!(self, TaskState::Running | TaskState::Processing)
    }
    fn is_finished(self) -> bool {
        matches!(self, TaskState::Done | TaskState::Failed | TaskState::Cancelled)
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
}

pub type RunFuture = Pin<Box<dyn Future<Output = Result<DlDone>> + Send>>;
pub type EventFn = Arc<dyn Fn(Event) + Send + Sync>;
pub type RunFn = Arc<dyn Fn(DownloadRequest, CancelToken, Arc<AtomicU32>, EventFn) -> RunFuture + Send + Sync>;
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
}

#[derive(Clone)]
pub struct Queue {
    inner: Arc<Mutex<Inner>>,
    run: RunFn,
    sink: SinkFn,
}

impl Queue {
    pub fn new(run: RunFn, sink: SinkFn, max_concurrent: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner { tasks: vec![], next_id: 1, max_concurrent: max_concurrent.max(1) })),
            run,
            sink,
        }
    }

    pub fn set_concurrency(&self, n: usize) {
        self.inner.lock().unwrap().max_concurrent = n.clamp(1, 6);
        self.pump();
    }

    pub fn list(&self) -> Vec<TaskView> {
        self.inner.lock().unwrap().tasks.iter().map(|t| t.view.clone()).collect()
    }

    pub fn enqueue(&self, job: Job) -> u64 {
        let view;
        let id;
        {
            let mut g = self.inner.lock().unwrap();
            id = g.next_id;
            g.next_id += 1;
            view = TaskView {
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
            };
            g.tasks.push(Task {
                view: view.clone(),
                req: job.req,
                cancel: CancelToken::new(),
                pid: Arc::new(AtomicU32::new(0)),
                last_emit: Instant::now() - Duration::from_secs(1),
            });
        }
        (self.sink)(view);
        self.pump();
        id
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

    /// 移除一个已结束的任务。返回是否移除成功。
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

    /// 在并发上限内启动排队中的任务。
    fn pump(&self) {
        loop {
            let started = {
                let mut g = self.inner.lock().unwrap();
                let running = g.tasks.iter().filter(|t| t.view.state.is_active()).count();
                if running >= g.max_concurrent {
                    return;
                }
                let Some(t) = g.tasks.iter_mut().find(|t| t.view.state == TaskState::Queued) else { return };
                t.view.state = TaskState::Running;
                (t.view.id, t.req.clone(), t.cancel.clone(), t.pid.clone(), t.view.clone())
            };
            let (id, req, cancel, pid, view) = started;
            (self.sink)(view);

            let q = self.clone();
            let run = self.run.clone();
            tokio::spawn(async move {
                let q2 = q.clone();
                let on_event: EventFn = Arc::new(move |ev| q2.apply_event(id, ev));
                let res = run(req, cancel.clone(), pid, on_event).await;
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
    }

    impl Harness {
        fn open_gate(&self) {
            self.open.store(true, Ordering::SeqCst);
        }
    }

    /// 假运行器：URL 含 "fail" 则失败；含 "gate" 则等待 open 标志；否则很快完成。
    fn harness(max: usize) -> Harness {
        let events: Arc<Mutex<Vec<TaskView>>> = Arc::default();
        let open = Arc::new(AtomicBool::new(false));
        let cur = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let (g2, c2, p2) = (open.clone(), cur.clone(), peak.clone());
        let run: RunFn = Arc::new(move |req, cancel, _pid, on_event| {
            let (g, c, p) = (g2.clone(), c2.clone(), p2.clone());
            Box::pin(async move {
                let now = c.fetch_add(1, Ordering::SeqCst) + 1;
                p.fetch_max(now, Ordering::SeqCst);
                let res = async {
                    on_event(Event::Download { status: "downloading".into(), downloaded: 50, total: Some(100), speed_bps: Some(10), eta_secs: Some(1) });
                    if req.url.contains("gate") {
                        while !g.load(Ordering::SeqCst) {
                            if cancel.is_cancelled() {
                                return Err(AppError::cancelled());
                            }
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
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
        let ev2 = events.clone();
        let sink: SinkFn = Arc::new(move |v| ev2.lock().unwrap().push(v));
        Harness { q: Queue::new(run, sink, max), events, open, peak }
    }

    async fn wait_state(q: &Queue, id: u64, s: TaskState) -> TaskView {
        for _ in 0..200 {
            if let Some(v) = q.list().into_iter().find(|v| v.id == id) {
                if v.state == s {
                    return v;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("task {id} never reached {s:?}; now: {:?}", q.list());
    }

    #[tokio::test]
    async fn runs_to_done_and_records_file() {
        let h = harness(2);
        let id = h.q.enqueue(job("https://a/ok"));
        let v = wait_state(&h.q, id, TaskState::Done).await;
        assert_eq!(v.percent, 100.0);
        assert!(v.filepath.unwrap().ends_with(".mp4"));
        // 事件流里出现过 running / processing / done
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
    async fn failure_is_recorded_and_retry_requeues() {
        let h = harness(1);
        let id = h.q.enqueue(job("https://a/fail"));
        let v = wait_state(&h.q, id, TaskState::Failed).await;
        assert_eq!(v.error_kind.as_deref(), Some("network"));
        assert_eq!(v.error.as_deref(), Some("boom"));
        h.q.retry(id);
        // 再次失败（同一个 URL），但证明确实重新跑了一遍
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
        h.q.cancel(b); // 排队中的：立刻取消
        assert_eq!(h.q.list().iter().find(|v| v.id == b).unwrap().state, TaskState::Cancelled);
        h.q.cancel(a); // 运行中的：触发取消令牌
        wait_state(&h.q, a, TaskState::Cancelled).await;
        // 被取消的可以重试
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
