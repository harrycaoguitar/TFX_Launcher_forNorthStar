# TFX Launcher 2.1.4

**中文** | [English](#english)

TFX Launcher 是面向《泰坦陨落 2》（Northstar 国际服 / 北极星国服 / 原版 / 原版带 Mod Vanilla+）与《泰坦陨落 1》（R1Delta）的**全原生轻量启动器**，基于 **Tauri 2 + Rust + Windows WebView2** 构建。

## 核心特性

- **极速轻量原生架构**：安装包约 `2.8 MB`，绿色便携版约 `3.2 MB`，常驻内存约 `39 MB`，Win32 原生进程快照 `< 2 ms`。
- **全模式一键启动与防误进官服保护**：
  - 支持 **NorthstarCN（国服）**、**NorthstarEN（国际服）**、**原版**、**原版带 Mod（Vanilla+）** 及 **泰坦陨落 1（R1Delta）**。
  - 启动前实盘校验核心文件与 `enabledmods.json`，防止误进官服或串台到 `R2Titanfall`。
- **北极星 CN 一键直连选服**：
  - 自动拉取全网 CN 在线房并按人数置顶，支持并发测速与实时人数查询。
  - 优先走主服官方鉴权进服，宕机时自动回退加密直连；自动适配 CN 1.17.7 与国际服 1.31.x 脚本接口。
- **内置 / 外部 EA 模拟器免冲突**：
  - 支持内置本地 LSX 3216 EA 模拟器与多账号切换。
  - 启动前自动检测内置/外部 EA 模拟器或已运行的 EA 客户端，自动附加 `-noOriginStartup`，避免重复拉起 EA App 冲突。
- **10 路国内镜像自动容灾下载**：首次安装 NorthstarCN / NorthstarEN / Vanilla+ 自动轮询国内镜像与直连兜底，无需加速器即可完成部署。
- **模组、皮肤与 Icepick 管理**：支持原生拖放导入（`.zip` / `.dds` / `.vtf` / 文件夹）、Thunderstore 模组商店、武器皮肤库备份恢复及三服独立模组配置。
- **17 套主题 & 5 语言界面**：支持简体中文、繁體中文、English、Deutsch、Français。

## 快速构建

请参阅 [BUILD.md](./BUILD.md)。

---

## English

TFX Launcher is a **native, lightweight launcher** built with **Tauri 2 + Rust + Windows WebView2** for *Titanfall 2* (Northstar Global / Northstar CN / Vanilla / Vanilla+) and *Titanfall 1* (R1Delta).

### Key Features

- **Ultra-Light Native Architecture**: ~`2.8 MB` installer, ~`3.2 MB` portable ZIP, ~`39 MB` RAM usage, and `< 2 ms` native Win32 process detection.
- **All-Mode Launch & Anti-Vanilla Fallback Guards**:
  - Supports **NorthstarCN**, **Northstar Global**, **Vanilla**, **Vanilla+**, and **Titanfall 1 (R1Delta)**.
  - Verifies core binaries and `enabledmods.json` on disk before every launch to prevent silent fallback to vanilla or profile cross-contamination.
- **One-Click Northstar CN Direct Connect**:
  - Fetches live CN servers sorted by player count with concurrent ping & player queries.
  - Uses masterserver authentication first with encrypted direct-connect fallback, automatically matching CN 1.17.7 and Global 1.31.x Squirrel APIs.
- **Conflict-Free Built-in & External EA Emulator Support**:
  - Built-in local LSX (port `3216`) EA emulator with multi-account switching.
  - Automatically detects built-in/external EA emulators or an already-running EA client and passes `-noOriginStartup` to prevent EA App startup conflicts.
- **10-Mirror Auto-Failover Installer**: Automatically cycles through mirrors and direct GitHub fallback for NorthstarCN, Northstar Global, and Vanilla+.
- **Mods, Skins & Icepick Management**: Native drag-and-drop import (`.zip` / `.dds` / `.vtf` / folders), Thunderstore browser, weapon skin vault with restore, and per-server mod profiles.
- **17 Themes & 5 Languages**: Simplified Chinese, Traditional Chinese, English, German, and French.

### Build from Source

See [BUILD.md](./BUILD.md).
