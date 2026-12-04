import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ErrorBanner } from "../components/ErrorBanner";
import { api } from "../lib/api";
import { formatDuration } from "../lib/format";
import { useAppStore } from "../lib/store";
import { asAppError, type AppError, type InfoResult } from "../lib/types";

export function DownloadPage() {
  const { t } = useTranslation();
  const settings = useAppStore((s) => s.settings);
  const env = useAppStore((s) => s.env);
  const setTab = useAppStore((s) => s.setTab);
  const showToast = useAppStore((s) => s.showToast);
  const refreshQueue = useAppStore((s) => s.refreshQueue);

  const [url, setUrl] = useState("");
  const [parsing, setParsing] = useState(false);
  const [info, setInfo] = useState<InfoResult | null>(null);
  const [err, setErr] = useState<AppError | null>(null);

  const [mode, setMode] = useState<"video" | "audio">("video");
  const [height, setHeight] = useState<string>("best");
  const [audioFormat, setAudioFormat] = useState<"mp3" | "m4a" | "opus">("mp3");

  const coreReady = Boolean(env?.ytdlp.installed && env?.ffmpeg.installed && env?.js.installed);

  const handleParse = async (targetUrl = url) => {
    const trimmed = targetUrl.trim();
    if (!trimmed) return;
    setParsing(true);
    setErr(null);
    setInfo(null);
    try {
      const res = await api.parseUrl(trimmed);
      setInfo(res);
      setHeight("best");
    } catch (e) {
      setErr(asAppError(e));
    } finally {
      setParsing(false);
    }
  };

  const handlePaste = async () => {
    try {
      const clip = await navigator.clipboard.readText();
      if (clip.trim()) {
        setUrl(clip.trim());
        if (clip.trim().startsWith("http://") || clip.trim().startsWith("https://")) {
          void handleParse(clip.trim());
        }
      }
    } catch {
      // 忽略剪贴板权限拒绝
    }
  };

  const enqueueCurrent = async (quickBest = false) => {
    const target = (info?.webpage_url || url).trim();
    if (!target) return;
    setErr(null);
    const chosenMode = quickBest ? "video" : mode;
    const chosenHeight = quickBest || chosenMode === "audio" || height === "best" ? null : Number(height);
    const label =
      chosenMode === "audio"
        ? audioFormat.toUpperCase()
        : chosenHeight
          ? `${chosenHeight}p`
          : info?.max_height
            ? `Best (${info.max_height}p)`
            : "Best";

    try {
      await api.enqueueDownload({
        url: target,
        mode: chosenMode,
        height: chosenHeight,
        audio_format: chosenMode === "audio" ? audioFormat : null,
        title: info?.title ?? null,
        thumbnail: info?.thumbnail ?? null,
        label,
      });
      await refreshQueue();
      showToast(t("download.addedToast"));
      setTab("queue");
    } catch (e) {
      setErr(asAppError(e));
    }
  };

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>{t("download.heading")}</h2>
          <p>
            {settings?.use_cookies ? (
              <span className="badge badge-ok">{t("download.cookieActive")}</span>
            ) : (
              <span className="badge badge-neutral">{t("download.cookieOff")}</span>
            )}
          </p>
        </div>
      </div>

      {!coreReady && (
        <div className="alert alert-warn row-between">
          <span>{t("app.envNeedsSetup")}</span>
          <button className="btn btn-sm" onClick={() => setTab("wizard")}>
            {t("app.nav.wizard")}
          </button>
        </div>
      )}

      <div className="card">
        <div className="row" style={{ width: "100%" }}>
          <input
            className="input"
            style={{ flex: 1, minWidth: 260 }}
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void handleParse();
            }}
            placeholder={t("download.urlPlaceholder")}
          />
          <button className="btn" onClick={() => void handlePaste()}>
            {t("download.paste")}
          </button>
          <button
            className="btn btn-primary"
            disabled={parsing || !url.trim()}
            onClick={() => void handleParse()}
          >
            {parsing ? t("download.parsing") : t("download.parse")}
          </button>
          <button
            className="btn"
            disabled={parsing || !url.trim()}
            onClick={() => void enqueueCurrent(true)}
          >
            {t("download.quickDownload")}
          </button>
        </div>
      </div>

      {err && <ErrorBanner code={err.code} raw={err.message} />}

      {info && (
        <div className="card">
          {info.suspicious_n && <div className="alert alert-warn">{t("download.suspiciousN")}</div>}

          <div className={info.thumbnail ? "media-preview" : undefined}>
            {info.thumbnail && <img className="media-thumb" src={info.thumbnail} alt={info.title} />}
            <div>
              <h3 style={{ margin: "0 0 6px" }}>{info.title}</h3>
              <div className="row muted" style={{ marginBottom: 14 }}>
                {info.uploader && (
                  <span>
                    {t("download.uploader")}: {info.uploader}
                  </span>
                )}
                {info.duration !== null && (
                  <span>
                    {t("download.duration")}: {formatDuration(info.duration)}
                  </span>
                )}
                {info.extractor && <span className="badge badge-neutral">{info.extractor}</span>}
              </div>

              <div className="row" style={{ marginBottom: 12 }}>
                <label className="row" style={{ cursor: "pointer" }}>
                  <input
                    type="radio"
                    name="dl-mode"
                    checked={mode === "video"}
                    onChange={() => setMode("video")}
                  />
                  {t("download.modeVideo")}
                </label>
                <label className="row" style={{ cursor: "pointer" }}>
                  <input
                    type="radio"
                    name="dl-mode"
                    checked={mode === "audio"}
                    onChange={() => setMode("audio")}
                  />
                  {t("download.modeAudio")}
                </label>
              </div>

              <div className="row">
                {mode === "video" ? (
                  <select
                    aria-label={t("download.quality")}
                    className="select"
                    value={height}
                    onChange={(e) => setHeight(e.target.value)}
                  >
                    <option value="best">
                      {info.max_height > 0
                        ? t("download.bestQuality", { max: info.max_height })
                        : t("download.bestAuto")}
                    </option>
                    {info.heights.map((h) => (
                      <option key={h} value={String(h)}>
                        {t("download.heightOption", { h })}
                      </option>
                    ))}
                  </select>
                ) : (
                  <select
                    aria-label={t("download.audioFormat")}
                    className="select"
                    value={audioFormat}
                    onChange={(e) => setAudioFormat(e.target.value as "mp3" | "m4a" | "opus")}
                  >
                    <option value="mp3">MP3 (VBR Best)</option>
                    <option value="m4a">M4A (AAC)</option>
                    <option value="opus">Opus</option>
                  </select>
                )}

                <button className="btn btn-primary" onClick={() => void enqueueCurrent(false)}>
                  {t("download.addToQueue")}
                </button>
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
