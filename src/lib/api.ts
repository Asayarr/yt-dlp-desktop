import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  EnqueueArgs,
  EnvReport,
  FirefoxStatus,
  InfoResult,
  InstallEvent,
  InstallResult,
  MirrorGroup,
  PlaylistResult,
  RefreshMode,
  SelfTestResult,
  Settings,
  TaskView,
  UpdateInfo,
} from "./types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

// 浏览器预览 / 单元测试用的轻量内存 Mock，Tauri 真机运行时全部走原生 invoke
let mockSettings: Settings = {
  language: "zh-CN",
  download_dir: "C:\\Users\\Demo\\Downloads",
  concurrency: 2,
  proxy: { mode: "system", url: "" },
  use_cookies: true,
  cookie_batch_refresh: true,
  cookie_batch_size: 3,
  cookie_refresh_wait_secs: 8,
  firefox_profile: null,
  js_runtime: "auto",
  github_proxies: ["https://gh-proxy.com/", "https://ghfast.top/"],
};

let mockEnv: EnvReport = {
  ytdlp: { id: "ytdlp", installed: true, version: "2026.11.23", path: "C:\\tools\\yt-dlp.exe", origin: "managed", detail: null },
  ffmpeg: { id: "ffmpeg", installed: false, version: null, path: null, origin: null, detail: null },
  js: { id: "jsruntime", installed: true, version: "node 24.16.0", path: "D:\\node\\node.exe", origin: "system", detail: null },
  js_found: [{ kind: "node", path: "D:\\node\\node.exe", version: "24.16.0", origin: "system", supported: true }],
  proxy: "http://127.0.0.1:16895",
};

let mockFirefox: FirefoxStatus = {
  installed: true,
  exe: "C:\\Program Files\\Mozilla Firefox\\firefox.exe",
  profiles: [{ name: "default-release", path: "C:\\Firefox\\Profiles\\default-release", is_default: true }],
  selected_profile: "C:\\Firefox\\Profiles\\default-release",
  logged_in: false,
  error: null,
};

let mockTasks: TaskView[] = [];
let mockNextId = 1;
const mockQueueListeners = new Set<(v: TaskView) => void>();

export const api = {
  async getSettings(): Promise<Settings> {
    return isTauri() ? invoke<Settings>("get_settings") : { ...mockSettings };
  },
  async setSettings(settings: Settings): Promise<Settings> {
    if (isTauri()) return invoke<Settings>("set_settings", { settings });
    mockSettings = { ...settings };
    return { ...mockSettings };
  },
  async pickFolder(): Promise<string | null> {
    return isTauri() ? invoke<string | null>("pick_folder") : "D:\\Videos";
  },
  async envScan(): Promise<EnvReport> {
    return isTauri() ? invoke<EnvReport>("env_scan") : structuredClone(mockEnv);
  },
  async envInstall(component: string, allowUnverified = false, jsKind?: "deno" | "node"): Promise<InstallResult> {
    if (isTauri()) {
      return invoke<InstallResult>("env_install", {
        component,
        allowUnverified,
        jsKind: jsKind ?? null,
      });
    }
    if (component === "ffmpeg") {
      mockEnv.ffmpeg = { id: "ffmpeg", installed: true, version: "7.1.1", path: "C:\\tools\\ffmpeg", origin: "managed", detail: null };
    } else if (component === "ytdlp") {
      mockEnv.ytdlp = { id: "ytdlp", installed: true, version: "2026.11.23", path: "C:\\tools\\yt-dlp.exe", origin: "managed", detail: null };
    } else if (component === "jsruntime") {
      mockEnv.js = { id: "jsruntime", installed: true, version: "deno 2.9.8", path: "C:\\tools\\deno\\deno.exe", origin: "managed", detail: null };
    }
    return { component, source: "https://github.com/mock", official_source: true, verified: true };
  },
  async envCancelInstall(component: string): Promise<void> {
    if (isTauri()) await invoke("env_cancel_install", { component });
  },
  async envImportLocal(component: string): Promise<InstallResult | null> {
    if (isTauri()) return invoke<InstallResult | null>("env_import_local", { component });
    return api.envInstall(component);
  },
  async mirrorsTest(): Promise<MirrorGroup[]> {
    if (isTauri()) return invoke<MirrorGroup[]>("mirrors_test");
    return [
      {
        component: "ytdlp",
        results: [
          { url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe", official: true, ok: true, status: 200, latency_ms: 210, error: null },
          { url: "https://gh-proxy.com/https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe", official: false, ok: true, status: 200, latency_ms: 95, error: null },
        ],
      },
    ];
  },
  async ytdlpCheckUpdate(): Promise<UpdateInfo> {
    if (isTauri()) return invoke<UpdateInfo>("ytdlp_check_update");
    return { current: "2026.11.23", latest: "2026.11.23", has_update: false };
  },
  async envSelftest(): Promise<SelfTestResult> {
    if (isTauri()) return invoke<SelfTestResult>("env_selftest");
    return { ok: true, max_height: 1080, title: "Sintel Trailer", error_kind: null, error: null, js: "deno 2.9.8" };
  },
  async firefoxStatus(): Promise<FirefoxStatus> {
    return isTauri() ? invoke<FirefoxStatus>("firefox_status") : structuredClone(mockFirefox);
  },
  async firefoxOpenLogin(): Promise<void> {
    if (isTauri()) {
      await invoke("firefox_open_login");
      return;
    }
    mockFirefox.logged_in = true;
  },
  async firefoxRefreshCookies(): Promise<RefreshMode> {
    if (isTauri()) return invoke<RefreshMode>("firefox_refresh_cookies");
    return "minimized_cycle";
  },
  async parseUrl(url: string): Promise<InfoResult> {
    if (isTauri()) return invoke<InfoResult>("parse_url", { url });
    return {
      id: "demo123",
      title: "Sample 4K Showcase Video",
      uploader: "Demo Channel",
      duration: 185,
      thumbnail: null,
      webpage_url: url,
      extractor: "Youtube",
      heights: [2160, 1440, 1080, 720, 480, 360],
      max_height: 2160,
      has_audio: true,
      is_live: false,
      suspicious_n: false,
    };
  },
  async parsePlaylist(url: string): Promise<PlaylistResult> {
    if (isTauri()) return invoke<PlaylistResult>("parse_playlist", { url });
    return {
      title: "Demo Playlist",
      entries: [
        { id: "p1", title: "Episode 1", url: "https://www.youtube.com/watch?v=p1", duration: 120 },
        { id: "p2", title: "Episode 2", url: "https://www.youtube.com/watch?v=p2", duration: 150 },
        { id: "p3", title: "Episode 3", url: "https://www.youtube.com/watch?v=p3", duration: 180 },
        { id: "p4", title: "Episode 4", url: "https://www.youtube.com/watch?v=p4", duration: 200 },
      ],
    };
  },
  async enqueueDownload(args: EnqueueArgs): Promise<number> {
    if (isTauri()) return invoke<number>("enqueue_download", { args });
    const ids = await api.enqueueBatch([args]);
    return ids[0];
  },
  async enqueueBatch(items: EnqueueArgs[]): Promise<number[]> {
    if (isTauri()) return invoke<number[]>("enqueue_batch", { items });
    const ids: number[] = [];
    for (const args of items) {
      const id = mockNextId++;
      const view: TaskView = {
        id,
        url: args.url,
        title: args.title,
        thumbnail: args.thumbnail,
        label: args.label,
        state: "done",
        percent: 100,
        downloaded: 10_485_760,
        total: 10_485_760,
        speed_bps: null,
        eta_secs: null,
        filepath: `C:\\Users\\Demo\\Downloads\\${args.title ?? `video_${id}`}.mp4`,
        error_kind: null,
        error: null,
        auto_retried: false,
      };
      mockTasks = [...mockTasks, view];
      mockQueueListeners.forEach((fn) => fn(view));
      ids.push(id);
    }
    return ids;
  },
  async queueList(): Promise<TaskView[]> {
    return isTauri() ? invoke<TaskView[]>("queue_list") : [...mockTasks];
  },
  async queueCancel(id: number): Promise<void> {
    if (isTauri()) return invoke("queue_cancel", { id });
    mockTasks = mockTasks.map((t) => (t.id === id ? { ...t, state: "cancelled" } : t));
  },
  async queueRetry(id: number): Promise<void> {
    if (isTauri()) return invoke("queue_retry", { id });
    mockTasks = mockTasks.map((t) => (t.id === id ? { ...t, state: "done", percent: 100 } : t));
  },
  async queueRemove(id: number): Promise<boolean> {
    if (isTauri()) return invoke<boolean>("queue_remove", { id });
    mockTasks = mockTasks.filter((t) => t.id !== id);
    return true;
  },
  async queueClearFinished(): Promise<void> {
    if (isTauri()) return invoke("queue_clear_finished");
    mockTasks = mockTasks.filter(
      (t) =>
        t.state === "running" ||
        t.state === "processing" ||
        t.state === "queued" ||
        t.state === "refreshing_cookies"
    );
  },
  async revealDownload(id: number): Promise<void> {
    if (isTauri()) await invoke("reveal_download", { id });
  },
  async openDownload(id: number): Promise<void> {
    if (isTauri()) await invoke("open_download", { id });
  },
  async openDownloadDir(): Promise<void> {
    if (isTauri()) await invoke("open_download_dir");
  },
  async openUrl(url: string): Promise<void> {
    if (isTauri()) await invoke("open_url", { url });
  },
  async onEnvProgress(cb: (e: InstallEvent) => void): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return listen<InstallEvent>("env-progress", (ev) => cb(ev.payload));
  },
  async onQueueUpdate(cb: (t: TaskView) => void): Promise<UnlistenFn> {
    if (!isTauri()) {
      mockQueueListeners.add(cb);
      return () => {
        mockQueueListeners.delete(cb);
      };
    }
    return listen<TaskView>("queue-update", (ev) => cb(ev.payload));
  },
};
