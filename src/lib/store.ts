import { create } from "zustand";
import i18n from "../i18n";
import { api } from "./api";
import type {
  EnvReport,
  FirefoxStatus,
  InstallEvent,
  SelfTestResult,
  Settings,
  TaskView,
} from "./types";

export type TabKey = "wizard" | "download" | "queue" | "settings";

interface AppStore {
  tab: TabKey;
  setTab: (tab: TabKey) => void;

  settings: Settings | null;
  env: EnvReport | null;
  firefox: FirefoxStatus | null;
  scanning: boolean;

  installing: Record<string, boolean>;
  installEvents: Record<string, InstallEvent>;

  selftestRunning: boolean;
  selftest: SelfTestResult | null;

  tasks: TaskView[];
  toast: string | null;
  showToast: (msg: string) => void;

  bootstrap: () => Promise<void>;
  refreshEnv: () => Promise<void>;
  refreshFirefox: () => Promise<FirefoxStatus>;
  saveSettings: (next: Settings) => Promise<void>;
  installComponent: (component: string, allowUnverified?: boolean, jsKind?: "deno" | "node") => Promise<void>;
  importLocalComponent: (component: string) => Promise<boolean>;
  cancelInstall: (component: string) => Promise<void>;
  runSelfTest: () => Promise<void>;
  upsertTask: (view: TaskView) => void;
  refreshQueue: () => Promise<void>;
}

export const useAppStore = create<AppStore>((set, get) => ({
  tab: "wizard",
  setTab: (tab) => set({ tab }),

  settings: null,
  env: null,
  firefox: null,
  scanning: false,

  installing: {},
  installEvents: {},

  selftestRunning: false,
  selftest: null,

  tasks: [],
  toast: null,
  showToast: (msg) => {
    set({ toast: msg });
    setTimeout(() => {
      if (get().toast === msg) set({ toast: null });
    }, 3000);
  },

  async bootstrap() {
    const [settings, tasks] = await Promise.all([api.getSettings(), api.queueList()]);
    await i18n.changeLanguage(settings.language);
    set({ settings, tasks, scanning: true });
    const [env, firefox] = await Promise.all([api.envScan(), api.firefoxStatus()]);
    const allReady =
      env.ytdlp.installed &&
      env.ffmpeg.installed &&
      env.js.installed &&
      (!settings.use_cookies || (firefox.installed && firefox.logged_in === true));
    set({ env, firefox, scanning: false, tab: allReady ? "download" : "wizard" });
  },

  async refreshEnv() {
    set({ scanning: true });
    try {
      const [env, firefox] = await Promise.all([api.envScan(), api.firefoxStatus()]);
      set({ env, firefox });
    } finally {
      set({ scanning: false });
    }
  },

  async refreshFirefox() {
    const firefox = await api.firefoxStatus();
    set({ firefox });
    return firefox;
  },

  async saveSettings(next) {
    const saved = await api.setSettings(next);
    await i18n.changeLanguage(saved.language);
    set({ settings: saved });
    // 设置变化可能影响 JS 运行时、代理、Firefox Profile
    const [env, firefox] = await Promise.all([api.envScan(), api.firefoxStatus()]);
    set({ env, firefox });
  },

  async installComponent(component, allowUnverified = false, jsKind) {
    set((s) => ({ installing: { ...s.installing, [component]: true } }));
    try {
      await api.envInstall(component, allowUnverified, jsKind);
      const env = await api.envScan();
      set({ env });
    } finally {
      set((s) => {
        const next = { ...s.installing };
        delete next[component];
        return { installing: next };
      });
    }
  },

  async cancelInstall(component) {
    await api.envCancelInstall(component);
  },

  async importLocalComponent(component) {
    const res = await api.envImportLocal(component);
    if (!res) return false;
    const env = await api.envScan();
    set({ env });
    return true;
  },

  async runSelfTest() {
    set({ selftestRunning: true, selftest: null });
    try {
      const selftest = await api.envSelftest();
      set({ selftest });
    } finally {
      set({ selftestRunning: false });
    }
  },

  upsertTask(view) {
    set((s) => {
      const idx = s.tasks.findIndex((t) => t.id === view.id);
      if (idx === -1) return { tasks: [view, ...s.tasks] };
      const copy = [...s.tasks];
      copy[idx] = view;
      return { tasks: copy };
    });
  },

  async refreshQueue() {
    const tasks = await api.queueList();
    set({ tasks: [...tasks].reverse() });
  },
}));
