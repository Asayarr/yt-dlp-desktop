export type ProxyMode = "system" | "none" | "custom";
export type JsRuntimePref = "auto" | "deno" | "node";

export interface ProxyConfig {
  mode: ProxyMode;
  url: string;
}

export interface Settings {
  language: "zh-CN" | "en";
  download_dir: string;
  concurrency: number;
  proxy: ProxyConfig;
  use_cookies: boolean;
  cookie_batch_refresh: boolean;
  cookie_batch_size: number;
  cookie_refresh_wait_secs: number;
  firefox_profile: string | null;
  js_runtime: JsRuntimePref;
  github_proxies: string[];
}

export interface ComponentStatus {
  id: string;
  installed: boolean;
  version: string | null;
  path: string | null;
  origin: "managed" | "system" | null;
  detail: string | null;
}

export interface JsRuntime {
  kind: "deno" | "node";
  path: string;
  version: string;
  origin: "managed" | "system";
  supported: boolean;
}

export interface EnvReport {
  ytdlp: ComponentStatus;
  ffmpeg: ComponentStatus;
  js: ComponentStatus;
  js_found: JsRuntime[];
  proxy: string | null;
}

export interface InstallEvent {
  component: string;
  stage: "probing" | "checksum" | "downloading" | "extracting" | "verifying" | "done";
  downloaded: number;
  total: number | null;
  speed_bps: number;
  source: string | null;
  message: string | null;
}

export interface InstallResult {
  component: string;
  source: string;
  official_source: boolean;
  verified: boolean;
}

export interface FirefoxProfile {
  name: string;
  path: string;
  is_default: boolean;
}

export interface FirefoxStatus {
  installed: boolean;
  exe: string | null;
  profiles: FirefoxProfile[];
  selected_profile: string | null;
  logged_in: boolean | null;
  error: string | null;
}

export type RefreshMode = "minimized_cycle" | "background_tab";

export interface InfoResult {
  id: string;
  title: string;
  uploader: string | null;
  duration: number | null;
  thumbnail: string | null;
  webpage_url: string;
  extractor: string | null;
  heights: number[];
  max_height: number;
  has_audio: boolean;
  is_live: boolean;
  suspicious_n: boolean;
}

export interface PlaylistEntry {
  id: string;
  title: string;
  url: string;
  duration: number | null;
}

export interface PlaylistResult {
  title: string;
  entries: PlaylistEntry[];
}

export type TaskState =
  | "queued"
  | "refreshing_cookies"
  | "running"
  | "processing"
  | "done"
  | "failed"
  | "cancelled";

export interface TaskView {
  id: number;
  url: string;
  title: string | null;
  thumbnail: string | null;
  label: string;
  state: TaskState;
  percent: number;
  downloaded: number;
  total: number | null;
  speed_bps: number | null;
  eta_secs: number | null;
  filepath: string | null;
  error_kind: string | null;
  error: string | null;
  auto_retried: boolean;
}

export interface EnqueueArgs {
  url: string;
  mode: "video" | "audio";
  height: number | null;
  audio_format: string | null;
  title: string | null;
  thumbnail: string | null;
  label: string;
}

export interface ProbeResult {
  url: string;
  official: boolean;
  ok: boolean;
  status: number | null;
  latency_ms: number | null;
  error: string | null;
}

export interface MirrorGroup {
  component: string;
  results: ProbeResult[];
}

export interface UpdateInfo {
  current: string | null;
  latest: string | null;
  has_update: boolean;
}

export interface SelfTestResult {
  ok: boolean;
  max_height: number;
  title: string | null;
  error_kind: string | null;
  error: string | null;
  js: string | null;
}

export interface AppError {
  code: string;
  message: string;
}

export function asAppError(e: unknown): AppError {
  if (e && typeof e === "object" && "code" in e && "message" in e) {
    return { code: String((e as AppError).code), message: String((e as AppError).message) };
  }
  return { code: "unknown", message: e instanceof Error ? e.message : String(e) };
}
