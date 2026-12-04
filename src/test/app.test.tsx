import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import "../i18n";
import en from "../i18n/en.json";
import zhCN from "../i18n/zh-CN.json";
import { App } from "../App";
import { formatBytes, formatDuration } from "../lib/format";

function flattenKeys(obj: Record<string, unknown>, prefix = ""): string[] {
  const keys: string[] = [];
  for (const [k, v] of Object.entries(obj)) {
    const next = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === "object" && !Array.isArray(v)) {
      keys.push(...flattenKeys(v as Record<string, unknown>, next));
    } else {
      keys.push(next);
    }
  }
  return keys.sort();
}

describe("i18n & format helpers", () => {
  it("keeps zh-CN and en translation keys strictly in sync", () => {
    expect(flattenKeys(zhCN)).toEqual(flattenKeys(en));
  });

  it("formats bytes and durations", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1024 * 1024)).toBe("1.0 MB");
    expect(formatDuration(65)).toBe("01:05");
    expect(formatDuration(3661)).toBe("1:01:01");
  });
});

describe("App workflow (mock backend)", () => {
  it("renders Setup Wizard when a component is missing and installs it on click", async () => {
    render(<App />);
    expect(await screen.findByText("运行环境检测与配置")).toBeInTheDocument();
    expect(screen.getByText("FFmpeg 音视频组件")).toBeInTheDocument();

    // 点击一键安装缺失组件
    const btn = screen.getByRole("button", { name: /一键安装缺失组件/ });
    fireEvent.click(btn);

    // FFmpeg 变为受管已就绪
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: /一键安装缺失组件/ })).not.toBeInTheDocument();
    });
  });

  it("parses a URL, picks quality, enqueues download, and switches language", async () => {
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /解析下载/ }));

    const input = screen.getByPlaceholderText(/粘贴视频链接/);
    fireEvent.change(input, { target: { value: "https://www.youtube.com/watch?v=demo123" } });
    fireEvent.click(screen.getByRole("button", { name: "解析链接" }));

    expect(await screen.findByText("Sample 4K Showcase Video")).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "最高 2160p（MP4/MKV）" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "加入下载队列" }));
    expect(await screen.findByText("已完成")).toBeInTheDocument();

    // 切到设置并切换英文界面
    fireEvent.click(screen.getByRole("button", { name: "设置" }));
    const langSelect = screen.getByLabelText(/界面语言/);
    fireEvent.change(langSelect, { target: { value: "en" } });

    expect(await screen.findByText("General & Downloads")).toBeInTheDocument();
  });
});
