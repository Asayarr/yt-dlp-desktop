import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ErrorBanner } from "../components/ErrorBanner";
import { api } from "../lib/api";
import { formatBytes, formatDuration } from "../lib/format";
import { useAppStore } from "../lib/store";
import { asAppError, type TaskState } from "../lib/types";

function stateBadgeClass(s: TaskState): string {
  switch (s) {
    case "done":
      return "badge badge-ok";
    case "failed":
      return "badge badge-err";
    case "refreshing_cookies":
    case "running":
    case "processing":
      return "badge badge-warn";
    default:
      return "badge badge-neutral";
  }
}

export function QueuePage() {
  const { t } = useTranslation();
  const tasks = useAppStore((s) => s.tasks);
  const settings = useAppStore((s) => s.settings);
  const refreshQueue = useAppStore((s) => s.refreshQueue);
  const showToast = useAppStore((s) => s.showToast);

  const [manualRefreshing, setManualRefreshing] = useState(false);
  const [refreshErr, setRefreshErr] = useState<string | null>(null);

  const hasFinished = tasks.some(
    (x) => x.state === "done" || x.state === "failed" || x.state === "cancelled"
  );
  const guardOn = Boolean(settings?.use_cookies && settings.cookie_batch_refresh);

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>{t("queue.heading")}</h2>
        </div>
        <div className="row">
          {settings?.use_cookies && (
            <button
              className="btn"
              disabled={manualRefreshing}
              onClick={() => {
                setManualRefreshing(true);
                setRefreshErr(null);
                void api
                  .firefoxRefreshCookies()
                  .then(() => showToast(t("queue.refreshedToast")))
                  .catch((e) => setRefreshErr(asAppError(e).message))
                  .finally(() => setManualRefreshing(false));
              }}
            >
              {manualRefreshing ? t("queue.refreshingNow") : t("queue.refreshNow")}
            </button>
          )}
          {hasFinished && (
            <button
              className="btn"
              onClick={() => void api.queueClearFinished().then(() => refreshQueue())}
            >
              {t("queue.clearFinished")}
            </button>
          )}
        </div>
      </div>

      {guardOn && settings && (
        <div className="alert alert-ok">
          {t("queue.guardNotice", {
            size: settings.cookie_batch_size,
            wait: settings.cookie_refresh_wait_secs,
          })}
        </div>
      )}

      {refreshErr && <div className="alert alert-err mono">{refreshErr}</div>}

      {tasks.length === 0 ? (
        <div className="card muted">{t("queue.empty")}</div>
      ) : (
        tasks.map((task) => {
          const active =
            task.state === "running" ||
            task.state === "processing" ||
            task.state === "refreshing_cookies";
          const finished =
            task.state === "done" || task.state === "failed" || task.state === "cancelled";

          return (
            <div className="card" key={task.id}>
              <div className="row-between">
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div className="row">
                    <strong>{task.title || task.url}</strong>
                    <span className="badge badge-neutral">{task.label}</span>
                    <span className={stateBadgeClass(task.state)}>
                      {t(`queue.state.${task.state}`)}
                    </span>
                    {task.auto_retried && (
                      <span className="badge badge-warn">{t("queue.autoRetriedBadge")}</span>
                    )}
                  </div>
                  <div className="muted mono" style={{ marginTop: 3 }}>
                    {task.filepath || task.url}
                  </div>
                </div>

                <div className="row">
                  {(active || task.state === "queued") && (
                    <button
                      className="btn btn-sm"
                      onClick={() => void api.queueCancel(task.id).then(() => refreshQueue())}
                    >
                      {t("queue.cancel")}
                    </button>
                  )}
                  {(task.state === "failed" || task.state === "cancelled") && (
                    <button
                      className="btn btn-primary btn-sm"
                      onClick={() => void api.queueRetry(task.id).then(() => refreshQueue())}
                    >
                      {t("queue.retry")}
                    </button>
                  )}
                  {task.state === "done" && task.filepath && (
                    <>
                      <button
                        className="btn btn-primary btn-sm"
                        onClick={() => void api.openDownload(task.id)}
                      >
                        {t("queue.openFile")}
                      </button>
                      <button
                        className="btn btn-sm"
                        onClick={() => void api.revealDownload(task.id)}
                      >
                        {t("queue.reveal")}
                      </button>
                    </>
                  )}
                  {finished && (
                    <button
                      className="btn btn-sm"
                      onClick={() => void api.queueRemove(task.id).then(() => refreshQueue())}
                    >
                      {t("queue.remove")}
                    </button>
                  )}
                </div>
              </div>

              {(task.state === "running" || task.state === "processing" || task.state === "done") && (
                <>
                  <div className="progress-track">
                    <div
                      className="progress-bar"
                      style={{ width: `${Math.min(100, task.percent)}%` }}
                    />
                  </div>
                  <div className="row-between muted" style={{ marginTop: 5 }}>
                    <span>
                      {formatBytes(task.downloaded)}
                      {task.total ? ` / ${formatBytes(task.total)}` : ""} ({task.percent.toFixed(1)}%)
                    </span>
                    {(task.state === "running" || task.state === "processing") && (
                      <span>
                        {task.speed_bps ? `${formatBytes(task.speed_bps)}/s` : ""}
                        {task.eta_secs !== null ? ` · ETA ${formatDuration(task.eta_secs)}` : ""}
                      </span>
                    )}
                  </div>
                </>
              )}

              {task.state === "failed" && task.error_kind && (
                <div style={{ marginTop: 10 }}>
                  <ErrorBanner code={task.error_kind} raw={task.error} />
                </div>
              )}
            </div>
          );
        })
      )}
    </div>
  );
}
