import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import "../i18n";
import i18n from "../i18n";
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
  it("renders Setup Wizard with anti-rotation account guidance and installs missing component", async () => {
    await i18n.changeLanguage("zh-CN");
    render(<App />);
    expect(await screen.findByText("运行环境检测与配置")).toBeInTheDocument();
    expect(screen.getByText(/切勿频繁切换账号/)).toBeInTheDocument();

    const btn = screen.getByRole("button", { name: /一键安装缺失组件/ });
    fireEvent.click(btn);

    await waitFor(() => {
      expect(screen.queryByRole("button", { name: /一键安装缺失组件/ })).not.toBeInTheDocument();
    });
  });

  it("supports single parse, multi-line batch enqueue, playlist expansion, and language switch", async () => {
    await i18n.changeLanguage("zh-CN");
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /解析下载/ }));

    // 1. 单链接解析
    const input = screen.getByPlaceholderText(/粘贴单个视频链接/);
    fireEvent.change(input, { target: { value: "https://www.youtube.com/watch?v=demo123" } });
    fireEvent.click(screen.getByRole("button", { name: "解析单集" }));

    expect(await screen.findByText("Sample 4K Showcase Video")).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "最高 2160p（MP4/MKV）" })).toBeInTheDocument();

    // 2. 展开播放列表
    fireEvent.change(input, {
      target: { value: "https://www.youtube.com/playlist?list=PL123" },
    });
    fireEvent.click(screen.getByRole("button", { name: "展开播放列表" }));
    expect(await screen.findByText(/播放列表：Demo Playlist/)).toBeInTheDocument();
    expect(screen.getByText(/1\. Episode 1/)).toBeInTheDocument();

    // 3. 多行批量入队（4 条链接，验证分批护航提示）
    fireEvent.change(input, {
      target: {
        value:
          "https://youtu.be/a1\nhttps://youtu.be/a2\nhttps://youtu.be/a3\nhttps://youtu.be/a4",
      },
    });
    expect(await screen.findByText(/已识别 4 条视频链接/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "批量加入队列（4 个）" }));

    expect(await screen.findByText(/Cookie 分批护航生效中/)).toBeInTheDocument();

    // 4. 切换到英文界面
    fireEvent.click(screen.getByRole("button", { name: "设置" }));
    const langSelect = screen.getByLabelText(/界面语言/);
    fireEvent.change(langSelect, { target: { value: "en" } });

    expect(await screen.findByText("General & Downloads")).toBeInTheDocument();
  });
});
