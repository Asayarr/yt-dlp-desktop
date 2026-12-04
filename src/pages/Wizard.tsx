import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../lib/api";
import { formatBytes } from "../lib/format";
import { useAppStore } from "../lib/store";
import { asAppError, type ComponentStatus, type InstallEvent } from "../lib/types";

const FIREFOX_DOWNLOAD_URL = "https://www.mozilla.org/firefox/new/";

export function WizardPage() {
  const { t } = useTranslation();
  const env = useAppStore((s) => s.env);
  const firefox = useAppStore((s) => s.firefox);
  const scanning = useAppStore((s) => s.scanning);
  const installing = useAppStore((s) => s.installing);
  const installEvents = useAppStore((s) => s.installEvents);
  const selftest = useAppStore((s) => s.selftest);
  const selftestRunning = useAppStore((s) => s.selftestRunning);
  const refreshEnv = useAppStore((s) => s.refreshEnv);
  const refreshFirefox = useAppStore((s) => s.refreshFirefox);
  const installComponent = useAppStore((s) => s.installComponent);
  const importLocalComponent = useAppStore((s) => s.importLocalComponent);
  const cancelInstall = useAppStore((s) => s.cancelInstall);
  const runSelfTest = useAppStore((s) => s.runSelfTest);
  const showToast = useAppStore((s) => s.showToast);

  const [errMsg, setErrMsg] = useState<string | null>(null);
  const [pollingLogin, setPollingLogin] = useState(false);

  // 点击“用 Firefox 打开 YouTube 登录”后每 3 秒自动轮询重检，检测到已登录自动停止
  useEffect(() => {
    if (!pollingLogin) return;
    const timer = setInterval(() => {
      void refreshFirefox().then((st) => {
        if (st.logged_in === true) setPollingLogin(false);
      });
    }, 3000);
    return () => clearInterval(timer);
  }, [pollingLogin, refreshFirefox]);

  const doInstall = async (comp: "ytdlp" | "ffmpeg" | "jsruntime", jsKind?: "deno" | "node") => {
    setErrMsg(null);
    try {
      await installComponent(comp, false, jsKind);
    } catch (e) {
      const ae = asAppError(e);
      if (ae.code === "checksum_unavailable") {
        if (window.confirm(t("wizard.unverifiedConfirm"))) {
          try {
            await installComponent(comp, true, jsKind);
          } catch (e2) {
            setErrMsg(asAppError(e2).message);
          }
        }
      } else if (ae.code !== "cancelled") {
        setErrMsg(`[${ae.code}] ${ae.message}`);
      }
    }
  };

  const missingComponents: Array<"ytdlp" | "ffmpeg" | "jsruntime"> = [];
  if (env && !env.ytdlp.installed) missingComponents.push("ytdlp");
  if (env && !env.ffmpeg.installed) missingComponents.push("ffmpeg");
  if (env && !env.js.installed) missingComponents.push("jsruntime");

  const installAllMissing = async () => {
    for (const c of missingComponents) {
      await doInstall(c);
    }
  };

  const renderProgress = (ev?: InstallEvent) => {
    if (!ev || ev.stage === "done") return null;
    const pct = ev.total && ev.total > 0 ? Math.min(100, Math.round((ev.downloaded / ev.total) * 100)) : null;
    return (
      <div style={{ marginTop: 10 }}>
        <div className="row-between muted">
          <span>
            {t(`wizard.stage.${ev.stage}`)}
            {ev.stage === "downloading" &&
              ` · ${formatBytes(ev.downloaded)}${ev.total ? ` / ${formatBytes(ev.total)}` : ""} (${formatBytes(ev.speed_bps)}/s)`}
          </span>
          {pct !== null && <span>{pct}%</span>}
        </div>
        {ev.source && <div className="muted mono">{ev.source}</div>}
        <div className="progress-track">
          <div className="progress-bar" style={{ width: `${pct ?? 35}%` }} />
        </div>
      </div>
    );
  };

  const renderToolCard = (
    comp: "ytdlp" | "ffmpeg" | "jsruntime",
    status: ComponentStatus | undefined,
    extraHint?: string | null
  ) => {
    const busy = Boolean(installing[comp]);
    const ev = installEvents[comp];
    const hasManagedDeno = env?.js_found.some((r) => r.kind === "deno" && r.origin === "managed" && r.supported);

    return (
      <div className="card" key={comp}>
        <div className="row-between">
          <div>
            <div className="row">
              <strong>{t(`wizard.cards.${comp}.title`)}</strong>
              {status?.installed ? (
                <span className={status.detail === "system_may_lack_ejs" ? "badge badge-warn" : "badge badge-ok"}>
                  {status.detail === "system_may_lack_ejs" ? t("wizard.warnBadge") : t("wizard.readyBadge")}
                </span>
              ) : (
                <span className="badge badge-err">{t("wizard.missingBadge")}</span>
              )}
              {status?.version && <span className="badge badge-neutral">{status.version}</span>}
              {status?.origin && (
                <span className="badge badge-neutral">
                  {status.origin === "managed" ? t("wizard.originManaged") : t("wizard.originSystem")}
                </span>
              )}
            </div>
            <div className="muted" style={{ marginTop: 4 }}>
              {t(`wizard.cards.${comp}.desc`)}
            </div>
            {status?.path && (
              <div className="muted mono" style={{ marginTop: 3 }}>
                {status.path}
              </div>
            )}
            {extraHint && (
              <div className="muted" style={{ marginTop: 4, color: "var(--warn)" }}>
                {extraHint}
              </div>
            )}
          </div>

          <div className="row">
            {busy ? (
              <button className="btn btn-sm" onClick={() => void cancelInstall(comp)}>
                {t("wizard.cancel")}
              </button>
            ) : (
              <>
                {!status?.installed ? (
                  <button className="btn btn-primary btn-sm" onClick={() => void doInstall(comp)}>
                    {t("wizard.install")}
                  </button>
                ) : status.origin === "system" && comp === "ytdlp" ? (
                  <button className="btn btn-sm" onClick={() => void doInstall("ytdlp")}>
                    {t("wizard.reinstall")}
                  </button>
                ) : comp === "jsruntime" && !hasManagedDeno ? (
                  <button className="btn btn-sm" onClick={() => void doInstall("jsruntime", "deno")}>
                    {t("wizard.switchInstallDeno")}
                  </button>
                ) : null}
                {status?.origin !== "managed" && (
                  <button
                    className="btn btn-sm"
                    onClick={() => {
                      setErrMsg(null);
                      void importLocalComponent(comp)
                        .then((ok) => {
                          if (ok) showToast(t("wizard.importedToast"));
                        })
                        .catch((e) => setErrMsg(`[${asAppError(e).code}] ${asAppError(e).message}`));
                    }}
                  >
                    {t("wizard.importLocal")}
                  </button>
                )}
              </>
            )}
          </div>
        </div>
        {busy && renderProgress(ev)}
      </div>
    );
  };

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>{t("wizard.heading")}</h2>
          <p>{t("wizard.desc")}</p>
        </div>
        <div className="row">
          <button className="btn" disabled={scanning} onClick={() => void refreshEnv()}>
            {t("wizard.rescan")}
          </button>
          {missingComponents.length > 0 && (
            <button
              className="btn btn-primary"
              disabled={Object.keys(installing).length > 0}
              onClick={() => void installAllMissing()}
            >
              {t("wizard.installAll")} ({missingComponents.length})
            </button>
          )}
        </div>
      </div>

      {errMsg && <div className="alert alert-err mono">{errMsg}</div>}

      {renderToolCard(
        "ytdlp",
        env?.ytdlp,
        env?.ytdlp.detail === "system_may_lack_ejs" ? t("wizard.cards.ytdlp.systemHint") : null
      )}
      {renderToolCard("ffmpeg", env?.ffmpeg)}
      {renderToolCard(
        "jsruntime",
        env?.js,
        env?.js.detail === "version_too_old" ? t("wizard.cards.jsruntime.oldHint") : null
      )}

      {/* Card 4: Firefox 安装状态 */}
      <div className="card">
        <div className="row-between">
          <div>
            <div className="row">
              <strong>{t("wizard.cards.firefox.title")}</strong>
              {firefox?.installed ? (
                <span className="badge badge-ok">{t("wizard.readyBadge")}</span>
              ) : (
                <span className="badge badge-err">{t("wizard.missingBadge")}</span>
              )}
            </div>
            <div className="muted" style={{ marginTop: 4 }}>
              {t("wizard.cards.firefox.desc")}
            </div>
            {firefox?.exe && (
              <div className="muted mono" style={{ marginTop: 3 }}>
                {firefox.exe}
              </div>
            )}
          </div>
          {!firefox?.installed && (
            <button className="btn btn-primary btn-sm" onClick={() => void api.openUrl(FIREFOX_DOWNLOAD_URL)}>
              {t("wizard.cards.firefox.downloadBtn")}
            </button>
          )}
        </div>
      </div>

      {/* Card 5: Firefox YouTube 登录态 */}
      <div className="card">
        <div className="row-between">
          <div>
            <div className="row">
              <strong>{t("wizard.cards.ytlogin.title")}</strong>
              {firefox?.logged_in === true ? (
                <span className="badge badge-ok">{t("wizard.cards.ytlogin.loggedIn")}</span>
              ) : firefox?.error === "cookie_db_locked" ? (
                <span className="badge badge-warn">{t("wizard.cards.ytlogin.locked")}</span>
              ) : firefox?.error === "no_profile" ? (
                <span className="badge badge-warn">{t("wizard.cards.ytlogin.noProfile")}</span>
              ) : (
                <span className="badge badge-err">{t("wizard.cards.ytlogin.loggedOut")}</span>
              )}
            </div>
            <div className="muted" style={{ marginTop: 4 }}>
              {t("wizard.cards.ytlogin.desc")}
            </div>
            {firefox?.selected_profile && (
              <div className="muted mono" style={{ marginTop: 3 }}>
                {firefox.selected_profile}
              </div>
            )}
            <div className="muted" style={{ marginTop: 4 }}>
              {t("wizard.cards.ytlogin.skipHint")}
            </div>
          </div>
          {firefox?.installed && firefox.logged_in !== true && (
            <div className="row">
              <button
                className="btn btn-primary btn-sm"
                onClick={() => {
                  setErrMsg(null);
                  void api
                    .firefoxOpenLogin()
                    .then(() => setPollingLogin(true))
                    .catch((e) => setErrMsg(asAppError(e).message));
                }}
              >
                {t("wizard.cards.ytlogin.loginBtn")}
              </button>
              {pollingLogin && (
                <button className="btn btn-sm" onClick={() => setPollingLogin(false)}>
                  {t("wizard.cards.ytlogin.stopPolling")}
                </button>
              )}
            </div>
          )}
        </div>
        {pollingLogin && (
          <div className="muted" style={{ marginTop: 8, color: "var(--accent)" }}>
            {t("wizard.cards.ytlogin.polling")}
          </div>
        )}
      </div>

      <div className="alert alert-warn">{t("wizard.cookieRisk")}</div>

      {/* 环境自检 */}
      <div className="card">
        <div className="row-between">
          <div>
            <strong>{t("wizard.selftest")}</strong>
            {selftestRunning && (
              <div className="muted" style={{ marginTop: 4 }}>
                {t("wizard.selftestRunning")}
              </div>
            )}
          </div>
          <button
            className="btn btn-primary"
            disabled={selftestRunning || !env?.ytdlp.installed}
            onClick={() => void runSelfTest()}
          >
            {selftestRunning ? t("wizard.installing") : t("wizard.selftest")}
          </button>
        </div>
        {selftest && (
          <div className={`alert ${selftest.ok ? "alert-ok" : "alert-err"}`} style={{ marginTop: 12, marginBottom: 0 }}>
            {selftest.ok
              ? t("wizard.selftestOk", { height: selftest.max_height, js: selftest.js ?? "auto" })
              : t("wizard.selftestFail", {
                  height: selftest.max_height,
                  reason: selftest.error ?? selftest.error_kind ?? "unknown",
                })}
          </div>
        )}
      </div>
    </div>
  );
}
