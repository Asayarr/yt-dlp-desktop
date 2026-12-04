import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../lib/api";
import { useAppStore } from "../lib/store";

interface Props {
  code: string;
  raw?: string | null;
}

const KNOWN_CODES = new Set([
  "login_required",
  "n_challenge",
  "ffmpeg_missing",
  "cookie_access",
  "geo",
  "network",
  "rate_limited",
  "unavailable",
  "bad_url",
  "no_ytdlp",
  "unknown",
]);

export function ErrorBanner({ code, raw }: Props) {
  const { t } = useTranslation();
  const setTab = useAppStore((s) => s.setTab);
  const [openRaw, setOpenRaw] = useState(false);

  const key = KNOWN_CODES.has(code) ? code : "unknown";
  const needsWizard = code === "n_challenge" || code === "ffmpeg_missing" || code === "no_ytdlp";
  const needsSettings = code === "network" || code === "cookie_access" || code === "geo";
  const needsLogin = code === "login_required";

  return (
    <div className="alert alert-err">
      <div className="row-between">
        <span>{t(`errors.${key}`)}</span>
        <div className="row">
          {needsWizard && (
            <button className="btn btn-sm" onClick={() => setTab("wizard")}>
              {t("errors.fixWizard")}
            </button>
          )}
          {needsSettings && (
            <button className="btn btn-sm" onClick={() => setTab("settings")}>
              {t("errors.fixSettings")}
            </button>
          )}
          {needsLogin && (
            <button
              className="btn btn-sm"
              onClick={() => {
                void api.firefoxOpenLogin();
                setTab("wizard");
              }}
            >
              {t("errors.fixLogin")}
            </button>
          )}
          {raw && (
            <button className="btn btn-sm" onClick={() => setOpenRaw((v) => !v)}>
              {t("errors.showRaw")}
            </button>
          )}
        </div>
      </div>
      {openRaw && raw && (
        <pre className="mono" style={{ marginTop: 8, whiteSpace: "pre-wrap", maxHeight: 160, overflowY: "auto" }}>
          {raw}
        </pre>
      )}
    </div>
  );
}
