# yt-dlp-desktop

**简体中文** | [English](./README.md)

> **Vibe Coding 声明**：本项目是一个 **vibe coding** 项目，由 [@Asayarr](https://github.com/Asayarr) 借助 AI（**Google Antigravity**）协作开发完成。

一款基于官方 [yt-dlp](https://github.com/yt-dlp/yt-dlp) 底层构建的轻量级 Windows 桌面软件（`Tauri 2 + React + TypeScript + Rust`）。核心目标是**零命令行完成全套运行环境配置**，解决高画质合并、YouTube `n` 签名挑战、Firefox 登录 Cookie 与国内/弱网下载失败痛点。

---

## 核心特性

- **一键环境向导**（所有组件安装在 `%LOCALAPPDATA%\yt-dlp-desktop\tools\` 私有目录，**不污染系统 PATH、无需管理员权限**）：
  - **yt-dlp 核心引擎**：使用官方独立版 `.exe`（内置 `yt-dlp-ejs` 解题脚本）。
  - **FFmpeg + FFprobe**：支持 1080p/2K/4K 音视频自动合并及纯音频提取（`MP3` / `M4A` / `Opus`）。
  - **JavaScript 运行时（`Deno` / `Node.js`）**：自动注入 `--js-runtimes` 解开 YouTube 的 **`n` 签名挑战**，告别只能下 360p 的限制（本机已有 Node >= 20 可直接复用，也可一键加装沙箱更安全的受管 Deno）。
  - **Firefox 与 YouTube 登录态检测**：自动识别本机 Firefox 配置目录并检测是否已登录 YouTube/Google，支持一键拉起 Firefox 登录页并每 3 秒自动轮询重检。
- **多镜像防失败 + 官方 SHA-256 强校验**：
  - 支持系统代理继承（默认）、直连或自定义 HTTP/SOCKS5 代理（同时作用于组件安装与 `yt-dlp` 下载）。
  - 内置官方源 + 可编辑的 GitHub 加速镜像（如 `gh-proxy.com`、`ghfast.top`）+ `gyan.dev` / `npmmirror` 备用源，并发测速优选、单源超时/断流自动回退并支持断点续传。
  - **安全防篡改**：通过第三方镜像下载的文件均强制与**官方源 SHA-256 校验和**比对，不一致一律丢弃。
- **真实环境自检**：内置“一键环境自检”，通过真实短视频解析确认返回 >360p 画质，验证 `n` 签名挑战确实已被解开。
- **防 Cookie 轮换失效分批护航（v0.2.0 核心升级）**：
  - 针对 YouTube 在连续请求后轮换会话 Cookie 导致 `yt-dlp` 报 `cookies 已失效`、`HTTP 403` 或机器人验证的痛点，开启 Firefox Cookie 时队列默认按**每批 3 个（可调）+ 串行执行**调度，并在**每一批开始前自动让 Firefox 打开一次 YouTube 刷新 Cookie**（Firefox 未运行时自动最小化启动 -> 等待约 8 秒 -> 发送 `WM_CLOSE` 优雅退出将 WAL 合并刷盘；Firefox 已运行时走 `--url-background` 后台标签页刷新不打扰你浏览网页）。
  - **中途失效自动自愈**：若下载中途仍偶发遇到 Cookie 作废 / `403` / 机器人验证，自动触发一次 Firefox 刷新 Cookie 并自动重试该任务（单任务最多自动重试 1 次）。
- **单条解析、多链接批量粘贴与播放列表展开**：
  - 支持单视频清晰度选择、**多行视频链接一键批量入队**，以及 **YouTube 播放列表快速展开勾选**（`--flat-playlist`）；
  - 支持实时进度/速度/ETA、取消（清理整棵子进程树）、失败重试，以及常见报错的一键修复引导。
- **中英双语 & 深浅色自适应**：默认简体中文，可在设置中随时切换为英文。

---

## Cookie 隐私与防风控最佳实践

- **隐私保护**：软件仅在本地将 Firefox 的 `cookies.sqlite` 复制到临时目录后只读检查登录相关 Cookie 的**名称与过期时间**（`SELECT name, expiry`），**绝不读取、记录、落盘或上传任何 Cookie 值**，临时副本用完即删。
- **固定单账号 + 每批 3 个刷新，切勿频繁换号**：YouTube 会在连续请求中动态轮换会话 Cookie。实战表明，**固定使用同一个稳定的备用账号保持登录，并配合“每批只下 3 个 + 批前让 Firefox 刷新一次 YouTube”** 最稳妥；相反，在同一设备/IP 下**频繁切换账号反而更容易被 Google 判定为异常风控**。你可以在「设置」中随时调整每批数量、等待秒数或关闭 Cookie。

---

## 本地开发与打包

### 环境要求
- [Node.js](https://nodejs.org/) >= 20
- [Rust](https://rustup.rs/) stable (`x86_64-pc-windows-msvc`) + Visual Studio C++ Build Tools

### 常用命令
```powershell
# 安装前端依赖
npm install

# 启动开发模式
npm run tauri dev

# 运行前端与 Rust 单元测试
npm run test
cd src-tauri; cargo test --lib

# 打包发布版 exe 与 NSIS 安装包
npm run tauri build
```

构建产物位置：
- 单文件绿色版可执行程序：`src-tauri/target/release/yt-dlp-desktop.exe`
- NSIS 安装包：`src-tauri/target/release/bundle/nsis/yt-dlp-desktop_0.2.0_x64-setup.exe`

---

## 免责声明与致谢

- 本软件仅供个人学习交流及下载您拥有合法授权的内容，请遵守所在地法律法规与对应平台的版权及服务条款。
- 致谢：[yt-dlp](https://github.com/yt-dlp/yt-dlp)、[FFmpeg](https://ffmpeg.org/)、[Deno](https://deno.com/)、[Tauri](https://tauri.app/)。FFmpeg 等外部组件由用户在运行向导时按需下载，不随本仓库或安装包分发。
- 开源协议：[MIT](./LICENSE)
