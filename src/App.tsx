import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { api } from "./lib/api";
import { useAppStore, type TabKey } from "./lib/store";
import { DownloadPage } from "./pages/Download";
import { QueuePage } from "./pages/Queue";
import { SettingsPage } from "./pages/Settings";
import { WizardPage } from "./pages/Wizard";

export function App() {
  const { t } = useTranslation();
  const tab = useAppStore((s) => s.tab);
  const setTab = useAppStore((s) => s.setTab);
  const tasks = useAppStore((s) => s.tasks);
  const env = useAppStore((s) => s.env);
  const toast = useAppStore((s) => s.toast);
  const bootstrap = useAppStore((s) => s.bootstrap);
  const upsertTask = useAppStore((s) => s.upsertTask);

  useEffect(() => {
    void bootstrap();
    const unlistenEnvP = api.onEnvProgress((ev) => {
      useAppStore.setState((s) => ({
        installEvents: { ...s.installEvents, [ev.component]: ev },
      }));
    });
    const unlistenQueueP = api.onQueueUpdate((view) => {
      upsertTask(view);
    });
    return () => {
      void unlistenEnvP.then((fn) => fn());
      void unlistenQueueP.then((fn) => fn());
    };
  }, [bootstrap, upsertTask]);

  const activeCount = tasks.filter(
    (x) => x.state === "running" || x.state === "processing" || x.state === "queued"
  ).length;
  const missingCount =
    (env && !env.ytdlp.installed ? 1 : 0) +
    (env && !env.ffmpeg.installed ? 1 : 0) +
    (env && !env.js.installed ? 1 : 0);

  const navItems: Array<{ key: TabKey; badge?: number }> = [
    { key: "wizard", badge: missingCount > 0 ? missingCount : undefined },
    { key: "download" },
    { key: "queue", badge: activeCount > 0 ? activeCount : undefined },
    { key: "settings" },
  ];

  return (
    <div className="layout">
      <aside className="sidebar">
        <div className="brand">
          <h1>{t("app.title")}</h1>
          <p>{t("app.subtitle")}</p>
        </div>

        {navItems.map((item) => (
          <button
            key={item.key}
            className={`nav-btn ${tab === item.key ? "active" : ""}`}
            onClick={() => setTab(item.key)}
          >
            <span>{t(`app.nav.${item.key}`)}</span>
            {item.badge !== undefined && (
              <span className="badge badge-neutral" style={{ fontSize: 11 }}>
                {item.badge}
              </span>
            )}
          </button>
        ))}

        <div className="sidebar-footer">
          <button className="btn" style={{ width: "100%" }} onClick={() => void api.openDownloadDir()}>
            {t("app.openFolder")}
          </button>
        </div>
      </aside>

      <main className="content">
        {tab === "wizard" && <WizardPage />}
        {tab === "download" && <DownloadPage />}
        {tab === "queue" && <QueuePage />}
        {tab === "settings" && <SettingsPage />}
      </main>

      {toast && <div className="toast">{toast}</div>}
    </div>
  );
}
