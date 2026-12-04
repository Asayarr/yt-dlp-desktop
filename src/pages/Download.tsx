import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { ErrorBanner } from "../components/ErrorBanner";
import { api } from "../lib/api";
import { formatDuration } from "../lib/format";
import { useAppStore } from "../lib/store";
import {
  asAppError,
  type AppError,
  type EnqueueArgs,
  type InfoResult,
  type PlaylistResult,
} from "../lib/types";

const PRESET_HEIGHTS = [2160, 1440, 1080, 720, 480, 360];

export function DownloadPage() {
  const { t } = useTranslation();
  const settings = useAppStore((s) => s.settings);
  const env = useAppStore((s) => s.env);
  const setTab = useAppStore((s) => s.setTab);
  const showToast = useAppStore((s) => s.showToast);
  const refreshQueue = useAppStore((s) => s.refreshQueue);

  const [rawInput, setRawInput] = useState("");
  const [parsing, setParsing] = useState(false);
  const [expanding, setExpanding] = useState(false);
  const [info, setInfo] = useState<InfoResult | null>(null);
  const [playlist, setPlaylist] = useState<PlaylistResult | null>(null);
  const [selectedIds, setSelectedIds] = useState<Record<string, boolean>>({});
  const [err, setErr] = useState<AppError | null>(null);

  const [mode, setMode] = useState<"video" | "audio">("video");
  const [height, setHeight] = useState<string>("best");
  const [audioFormat, setAudioFormat] = useState<"mp3" | "m4a" | "opus">("mp3");

  const coreReady = Boolean(env?.ytdlp.installed && env?.ffmpeg.installed && env?.js.installed);

  const urls = useMemo(
    () =>
      rawInput
        .split(/\r?\n/)
        .map((l) => l.trim())
        .filter((l) => l.startsWith("http://") || l.startsWith("https://")),
    [rawInput]
  );

  const singleUrl = urls.length === 1 ? urls[0] : "";
  const isMulti = urls.length > 1;
  const looksLikePlaylist =
    singleUrl.includes("list=") || singleUrl.includes("/playlist") || singleUrl.includes("/@");

  const handleParse = async (target = singleUrl || rawInput.trim()) => {
    if (!target) return;
    setParsing(true);
    setErr(null);
    setInfo(null);
    setPlaylist(null);
    try {
      const res = await api.parseUrl(target);
      setInfo(res);
      setHeight("best");
    } catch (e) {
      setErr(asAppError(e));
    } finally {
      setParsing(false);
    }
  };

  const handleExpandPlaylist = async (target = singleUrl || rawInput.trim()) => {
    if (!target) return;
    setExpanding(true);
    setErr(null);
    setInfo(null);
    setPlaylist(null);
    try {
      const pl = await api.parsePlaylist(target);
      setPlaylist(pl);
      const all: Record<string, boolean> = {};
      pl.entries.forEach((e, i) => {
        all[`${i}:${e.url}`] = true;
      });
      setSelectedIds(all);
    } catch (e) {
      setErr(asAppError(e));
    } finally {
      setExpanding(false);
    }
  };

  const handlePaste = async () => {
    try {
      const clip = await navigator.clipboard.readText();
      if (clip.trim()) {
        setRawInput(clip.trim());
        const lines = clip
          .split(/\r?\n/)
          .map((s) => s.trim())
          .filter((s) => s.startsWith("http://") || s.startsWith("https://"));
        if (lines.length === 1 && !lines[0].includes("list=")) {
          void handleParse(lines[0]);
        }
      }
    } catch {
      // 忽略剪贴板权限拒绝
    }
  };

  const buildLabel = (chosenMode: "video" | "audio", chosenHeight: number | null, maxH?: number) => {
    if (chosenMode === "audio") return audioFormat.toUpperCase();
    if (chosenHeight) return `${chosenHeight}p`;
    return maxH && maxH > 0 ? `Best (${maxH}p)` : "Best";
  };

  const enqueueItems = async (items: Array<{ url: string; title?: string | null; thumbnail?: string | null }>, quickBest = false) => {
    if (items.length === 0) return;
    setErr(null);
    const chosenMode = quickBest ? "video" : mode;
    const chosenHeight = quickBest || chosenMode === "audio" || height === "best" ? null : Number(height);
    const label = buildLabel(chosenMode, chosenHeight, info?.max_height);

    const payload: EnqueueArgs[] = items.map((it) => ({
      url: it.url,
      mode: chosenMode,
      height: chosenHeight,
      audio_format: chosenMode === "audio" ? audioFormat : null,
      title: it.title ?? null,
      thumbnail: it.thumbnail ?? null,
      label,
    }));

    try {
      await api.enqueueBatch(payload);
      await refreshQueue();
      showToast(t("download.addedToast", { count: payload.length }));
      setTab("queue");
    } catch (e) {
      setErr(asAppError(e));
    }
  };

  const renderFormatControls = (heights: number[], maxHeight = 0) => (
    <>
      <div className="row" style={{ marginBottom: 10 }}>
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

      {mode === "video" ? (
        <select
          aria-label={t("download.quality")}
          className="select"
          value={height}
          onChange={(e) => setHeight(e.target.value)}
        >
          <option value="best">
            {maxHeight > 0 ? t("download.bestQuality", { max: maxHeight }) : t("download.bestAuto")}
          </option>
          {heights.map((h) => (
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
    </>
  );

  const selectedPlaylistEntries = playlist
    ? playlist.entries.filter((e, i) => selectedIds[`${i}:${e.url}`])
    : [];

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>{t("download.heading")}</h2>
          <p>
            {settings?.use_cookies && settings.cookie_batch_refresh ? (
              <span className="badge badge-ok">
                {t("download.cookieGuardBadge", { size: settings.cookie_batch_size })}
              </span>
            ) : settings?.use_cookies ? (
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
        <textarea
          className="input"
          rows={rawInput.includes("\n") ? 4 : 2}
          style={{ width: "100%", resize: "vertical", fontFamily: "inherit" }}
          value={rawInput}
          onChange={(e) => {
            setRawInput(e.target.value);
            if (e.target.value.includes("\n")) {
              setInfo(null);
              setPlaylist(null);
            }
          }}
          placeholder={t("download.urlPlaceholder")}
        />
        <div className="row" style={{ marginTop: 10 }}>
          <button className="btn" onClick={() => void handlePaste()}>
            {t("download.paste")}
          </button>
          {!isMulti && (
            <>
              <button
                className="btn btn-primary"
                disabled={parsing || expanding || !rawInput.trim()}
                onClick={() => void handleParse()}
              >
                {parsing ? t("download.parsing") : t("download.parse")}
              </button>
              <button
                className={looksLikePlaylist ? "btn btn-primary" : "btn"}
                disabled={parsing || expanding || !rawInput.trim()}
                onClick={() => void handleExpandPlaylist()}
              >
                {expanding ? t("download.expandingPlaylist") : t("download.expandPlaylist")}
              </button>
              <button
                className="btn"
                disabled={parsing || expanding || !rawInput.trim()}
                onClick={() => void enqueueItems([{ url: rawInput.trim() }], true)}
              >
                {t("download.quickDownload")}
              </button>
            </>
          )}
        </div>
      </div>

      {err && <ErrorBanner code={err.code} raw={err.message} />}

      {/* 多行批量链接面板 */}
      {isMulti && (
        <div className="card">
          <strong style={{ display: "block", marginBottom: 10 }}>
            {t("download.batchDetected", { count: urls.length })}
          </strong>
          <div className="row" style={{ alignItems: "flex-end" }}>
            <div>{renderFormatControls(PRESET_HEIGHTS)}</div>
            <button
              className="btn btn-primary"
              onClick={() => void enqueueItems(urls.map((u) => ({ url: u })))}
            >
              {t("download.batchEnqueue", { count: urls.length })}
            </button>
          </div>
        </div>
      )}

      {/* 播放列表展开面板 */}
      {playlist && !isMulti && (
        <div className="card">
          <div className="row-between" style={{ marginBottom: 10 }}>
            <strong>
              {t("download.playlistTitle", {
                title: playlist.title,
                total: playlist.entries.length,
                selected: selectedPlaylistEntries.length,
              })}
            </strong>
            <div className="row">
              <button
                className="btn btn-sm"
                onClick={() => {
                  const next: Record<string, boolean> = {};
                  playlist.entries.forEach((e, i) => {
                    next[`${i}:${e.url}`] = true;
                  });
                  setSelectedIds(next);
                }}
              >
                {t("download.selectAll")}
              </button>
              <button className="btn btn-sm" onClick={() => setSelectedIds({})}>
                {t("download.selectNone")}
              </button>
            </div>
          </div>

          <div
            style={{
              maxHeight: 240,
              overflowY: "auto",
              border: "1px solid var(--border)",
              borderRadius: 8,
              padding: "6px 10px",
              marginBottom: 12,
            }}
          >
            {playlist.entries.map((entry, idx) => {
              const key = `${idx}:${entry.url}`;
              return (
                <label
                  key={key}
                  className="row-between"
                  style={{ padding: "5px 0", borderBottom: "1px solid var(--border)", cursor: "pointer" }}
                >
                  <span className="row" style={{ flex: 1 }}>
                    <input
                      type="checkbox"
                      checked={Boolean(selectedIds[key])}
                      onChange={(e) => setSelectedIds({ ...selectedIds, [key]: e.target.checked })}
                    />
                    <span>
                      {idx + 1}. {entry.title}
                    </span>
                  </span>
                  {entry.duration !== null && (
                    <span className="muted">{formatDuration(entry.duration)}</span>
                  )}
                </label>
              );
            })}
          </div>

          <div className="row">
            {renderFormatControls(PRESET_HEIGHTS)}
            <button
              className="btn btn-primary"
              disabled={selectedPlaylistEntries.length === 0}
              onClick={() =>
                void enqueueItems(
                  selectedPlaylistEntries.map((e) => ({ url: e.url, title: e.title }))
                )
              }
            >
              {t("download.batchEnqueue", { count: selectedPlaylistEntries.length })}
            </button>
          </div>
        </div>
      )}

      {/* 单视频详情卡片 */}
      {info && !isMulti && (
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

              <div className="row">
                {renderFormatControls(info.heights, info.max_height)}
                <button
                  className="btn btn-primary"
                  onClick={() =>
                    void enqueueItems([
                      {
                        url: info.webpage_url || singleUrl,
                        title: info.title,
                        thumbnail: info.thumbnail,
                      },
                    ])
                  }
                >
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
