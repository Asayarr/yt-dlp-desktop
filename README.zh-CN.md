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
- **链接解析、清晰度选择与下载队列**：
  - 粘贴链接解析封面、标题、时长与可选分辨率 / 音频格式；
  - 支持多任务并发（1–6）、实时进度/速度/ETA、取消（清理整棵子进程树）、失败重试，以及针对常见报错（需登录、`n` 挑战失败、Cookie 锁库、网络异常等）的一键修复引导。
- **中英双语 & 深浅色自适应**：默认简体中文，可在设置中随时切换为英文。

---

## Cookie 隐私与账号安全说明

- **隐私保护**：软件仅在本地将 Firefox 的 `cookies.sqlite` 复制到临时目录后只读检查登录相关 Cookie 的**名称与过期时间**（`SELECT name, expiry`），**绝不读取、记录、落盘或上传任何 Cookie 值**，临时副本用完即删。
- **账号风控提示**：Google 可能会对携带 Cookie 的高频自动下载做风控限制，**强烈建议在 Firefox 中使用备用小号登录**，或仅在下载受限视频时开启 Cookie。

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
- NSIS 安装包：`src-tauri/target/release/bundle/nsis/yt-dlp-desktop_0.1.0_x64-setup.exe`

---

## 免责声明与致谢

- 本软件仅供个人学习交流及下载您拥有合法授权的内容，请遵守所在地法律法规与对应平台的版权及服务条款。
- 致谢：[yt-dlp](https://github.com/yt-dlp/yt-dlp)、[FFmpeg](https://ffmpeg.org/)、[Deno](https://deno.com/)、[Tauri](https://tauri.app/)。FFmpeg 等外部组件由用户在运行向导时按需下载，不随本仓库或安装包分发。
- 开源协议：[MIT](./LICENSE)
