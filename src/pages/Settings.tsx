import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../lib/api";
import { useAppStore } from "../lib/store";
import {
  asAppError,
  type JsRuntimePref,
  type MirrorGroup,
  type ProxyMode,
  type Settings,
  type UpdateInfo,
} from "../lib/types";

export function SettingsPage() {
  const { t } = useTranslation();
  const stored = useAppStore((s) => s.settings);
  const env = useAppStore((s) => s.env);
  const firefox = useAppStore((s) => s.firefox);
  const saveSettings = useAppStore((s) => s.saveSettings);
  const installComponent = useAppStore((s) => s.installComponent);
  const showToast = useAppStore((s) => s.showToast);

  const [draft, setDraft] = useState<Settings | null>(stored);
  const [newMirror, setNewMirror] = useState("");
  const [mirrorGroups, setMirrorGroups] = useState<MirrorGroup[] | null>(null);
  const [testingMirrors, setTestingMirrors] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    setDraft(stored);
  }, [stored]);

  if (!draft) return null;

  const commit = async (next = draft) => {
    setErr(null);
    try {
      await saveSettings(next);
      showToast(t("settings.saved"));
    } catch (e) {
      setErr(asAppError(e).message);
    }
  };

  const addMirror = () => {
    const m = newMirror.trim();
    if (!m.startsWith("http://") && !m.startsWith("https://")) return;
    const normalized = m.endsWith("/") ? m : `${m}/`;
    if (!draft.github_proxies.includes(normalized)) {
      setDraft({ ...draft, github_proxies: [...draft.github_proxies, normalized] });
    }
    setNewMirror("");
  };

  const moveMirrorUp = (idx: number) => {
    if (idx <= 0) return;
    const arr = [...draft.github_proxies];
    [arr[idx - 1], arr[idx]] = [arr[idx], arr[idx - 1]];
    setDraft({ ...draft, github_proxies: arr });
  };

  const removeMirror = (idx: number) => {
    setDraft({ ...draft, github_proxies: draft.github_proxies.filter((_, i) => i !== idx) });
  };

  const handleTestMirrors = async () => {
    setTestingMirrors(true);
    setErr(null);
    try {
      await saveSettings(draft);
      const res = await api.mirrorsTest();
      setMirrorGroups(res);
    } catch (e) {
      setErr(asAppError(e).message);
    } finally {
      setTestingMirrors(false);
    }
  };

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    setErr(null);
    try {
      const info = await api.ytdlpCheckUpdate();
      setUpdateInfo(info);
    } catch (e) {
      setErr(asAppError(e).message);
    } finally {
      setCheckingUpdate(false);
    }
  };

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>{t("settings.heading")}</h2>
        </div>
        <button className="btn btn-primary" onClick={() => void commit()}>
          {t("settings.save")}
        </button>
      </div>

      {err && <div className="alert alert-err mono">{err}</div>}

      {/* 常规设置 */}
      <div className="card">
        <h3 style={{ marginTop: 0 }}>{t("settings.general")}</h3>

        <div className="field">
          <label>{t("settings.language")}</label>
          <select
            aria-label={t("settings.language")}
            className="select"
            style={{ maxWidth: 260 }}
            value={draft.language}
            onChange={(e) => {
              const next = { ...draft, language: e.target.value as "zh-CN" | "en" };
              setDraft(next);
              void commit(next);
            }}
          >
            <option value="zh-CN">简体中文</option>
            <option value="en">English</option>
          </select>
        </div>

        <div className="field">
          <label>{t("settings.downloadDir")}</label>
          <div className="row">
            <input
              className="input"
              style={{ flex: 1 }}
              value={draft.download_dir}
              onChange={(e) => setDraft({ ...draft, download_dir: e.target.value })}
              placeholder={t("settings.downloadDirPlaceholder")}
            />
            <button
              className="btn"
              onClick={() =>
                void api.pickFolder().then((p) => {
                  if (p) setDraft({ ...draft, download_dir: p });
                })
              }
            >
              {t("settings.browse")}
            </button>
          </div>
        </div>

        <div className="row" style={{ gap: 24 }}>
          <div className="field">
            <label>{t("settings.concurrency")}</label>
            <input
              type="number"
              min={1}
              max={6}
              className="input"
              style={{ width: 100 }}
              value={draft.concurrency}
              onChange={(e) => setDraft({ ...draft, concurrency: Number(e.target.value) || 1 })}
            />
          </div>

          <div className="field" style={{ flex: 1, minWidth: 260 }}>
            <label>{t("settings.jsPref")}</label>
            <select
              className="select"
              value={draft.js_runtime}
              onChange={(e) => setDraft({ ...draft, js_runtime: e.target.value as JsRuntimePref })}
            >
              <option value="auto">{t("settings.jsAuto")}</option>
              <option value="deno">{t("settings.jsDeno")}</option>
              <option value="node">{t("settings.jsNode")}</option>
            </select>
          </div>
        </div>
      </div>

      {/* Firefox Cookie */}
      <div className="card">
        <h3 style={{ marginTop: 0 }}>{t("settings.cookieSection")}</h3>
        <label className="row" style={{ cursor: "pointer", marginBottom: 12 }}>
          <input
            type="checkbox"
            checked={draft.use_cookies}
            onChange={(e) => setDraft({ ...draft, use_cookies: e.target.checked })}
          />
          <span>{t("settings.useCookies")}</span>
        </label>

        {draft.use_cookies && (
          <>
            <label className="row" style={{ cursor: "pointer", marginBottom: 12 }}>
              <input
                type="checkbox"
                checked={draft.cookie_batch_refresh}
                onChange={(e) =>
                  setDraft({ ...draft, cookie_batch_refresh: e.target.checked })
                }
              />
              <span>{t("settings.batchRefresh")}</span>
            </label>

            {draft.cookie_batch_refresh && (
              <div className="row" style={{ gap: 24, marginBottom: 6 }}>
                <div className="field">
                  <label>{t("settings.batchSize")}</label>
                  <input
                    type="number"
                    min={1}
                    max={10}
                    className="input"
                    style={{ width: 110 }}
                    value={draft.cookie_batch_size}
                    onChange={(e) =>
                      setDraft({ ...draft, cookie_batch_size: Number(e.target.value) || 3 })
                    }
                  />
                </div>
                <div className="field">
                  <label>{t("settings.refreshWait")}</label>
                  <input
                    type="number"
                    min={4}
                    max={25}
                    className="input"
                    style={{ width: 110 }}
                    value={draft.cookie_refresh_wait_secs}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        cookie_refresh_wait_secs: Number(e.target.value) || 8,
                      })
                    }
                  />
                </div>
              </div>
            )}

            <div className="field">
              <label>{t("settings.profileLabel")}</label>
              <select
                className="select"
                value={draft.firefox_profile ?? ""}
                onChange={(e) =>
                  setDraft({ ...draft, firefox_profile: e.target.value ? e.target.value : null })
                }
              >
                <option value="">{t("settings.profileAuto")}</option>
                {firefox?.profiles.map((p) => (
                  <option key={p.path} value={p.path}>
                    {p.name} — {p.path}
                  </option>
                ))}
              </select>
            </div>
          </>
        )}
      </div>

      {/* 代理 */}
      <div className="card">
        <h3 style={{ marginTop: 0 }}>{t("settings.proxySection")}</h3>
        <div className="row" style={{ marginBottom: 10 }}>
          {(["system", "none", "custom"] as ProxyMode[]).map((m) => (
            <label key={m} className="row" style={{ cursor: "pointer" }}>
              <input
                type="radio"
                name="proxy-mode"
                checked={draft.proxy.mode === m}
                onChange={() => setDraft({ ...draft, proxy: { ...draft.proxy, mode: m } })}
              />
              {t(`settings.proxy${m.charAt(0).toUpperCase()}${m.slice(1)}`)}
            </label>
          ))}
        </div>
        {draft.proxy.mode === "custom" && (
          <input
            className="input"
            style={{ width: "100%", marginBottom: 8 }}
            value={draft.proxy.url}
            onChange={(e) => setDraft({ ...draft, proxy: { ...draft.proxy, url: e.target.value } })}
            placeholder={t("settings.proxyUrlPlaceholder")}
          />
        )}
        <div className="muted">
          {env?.proxy ? t("settings.currentProxy", { proxy: env.proxy }) : t("settings.noActiveProxy")}
        </div>
      </div>

      {/* 镜像源管理 */}
      <div className="card">
        <div className="row-between" style={{ marginBottom: 10 }}>
          <h3 style={{ margin: 0 }}>{t("settings.mirrorSection")}</h3>
          <button className="btn btn-sm" disabled={testingMirrors} onClick={() => void handleTestMirrors()}>
            {testingMirrors ? t("settings.mirrorTesting") : t("settings.mirrorTest")}
          </button>
        </div>

        {draft.github_proxies.map((p, idx) => (
          <div className="row-between" key={p} style={{ padding: "5px 0", borderBottom: "1px solid var(--border)" }}>
            <span className="mono">{p}</span>
            <div className="row">
              <button className="btn btn-sm" disabled={idx === 0} onClick={() => moveMirrorUp(idx)}>
                {t("settings.mirrorMoveUp")}
              </button>
              <button className="btn btn-sm" onClick={() => removeMirror(idx)}>
                {t("settings.mirrorRemove")}
              </button>
            </div>
          </div>
        ))}

        <div className="row" style={{ marginTop: 10 }}>
          <input
            className="input"
            style={{ flex: 1 }}
            value={newMirror}
            onChange={(e) => setNewMirror(e.target.value)}
            placeholder={t("settings.mirrorAddPlaceholder")}
          />
          <button className="btn" onClick={addMirror}>
            {t("settings.mirrorAdd")}
          </button>
        </div>

        {mirrorGroups && (
          <div style={{ marginTop: 14 }}>
            {mirrorGroups.map((g) => (
              <div key={g.component} style={{ marginBottom: 10 }}>
                <strong style={{ textTransform: "uppercase", fontSize: 12 }}>{g.component}</strong>
                {g.results.map((r) => (
                  <div className="row-between muted" key={r.url} style={{ padding: "3px 0" }}>
                    <span className="mono" style={{ flex: 1 }}>
                      [{r.official ? t("settings.mirrorOfficial") : t("settings.mirrorProxy")}] {r.url}
                    </span>
                    <span className={r.ok ? "badge badge-ok" : "badge badge-err"}>
                      {r.ok ? `${r.latency_ms ?? 0} ms` : r.error ?? "FAIL"}
                    </span>
                  </div>
                ))}
              </div>
            ))}
          </div>
        )}
      </div>

      {/* yt-dlp 更新 */}
      <div className="card">
        <div className="row-between">
          <div>
            <h3 style={{ margin: 0 }}>{t("settings.updateSection")}</h3>
            {updateInfo && (
              <div className="muted" style={{ marginTop: 4 }}>
                {updateInfo.has_update
                  ? t("settings.hasUpdate", {
                      latest: updateInfo.latest ?? "",
                      current: updateInfo.current ?? "-",
                    })
                  : t("settings.upToDate", { ver: updateInfo.current ?? "-" })}
              </div>
            )}
          </div>
          <div className="row">
            <button className="btn" disabled={checkingUpdate} onClick={() => void handleCheckUpdate()}>
              {checkingUpdate ? t("settings.checkingUpdate") : t("settings.checkUpdate")}
            </button>
            {updateInfo?.has_update && (
              <button
                className="btn btn-primary"
                onClick={() => void installComponent("ytdlp").then(() => handleCheckUpdate())}
              >
                {t("settings.updateNow")}
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
