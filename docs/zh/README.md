<div align="center">
  <img src="../../assets/icon.png" width="88" height="88" alt="">
  <h1>Grok GUI</h1>
  <p><strong>Grok Build 的桌面工作台</strong></p>
  <p>在一个窗口里管理项目会话、审阅 Agent 的代码改动、查看 API 用量。</p>
  <p>
    <strong><a href="https://github.com/MingChous-jpg/Grok-GUI/releases/latest">下载 Grok GUI</a></strong>
    · <a href="https://mingchous-jpg.github.io/Grok-GUI/?lang=zh">项目官网</a>
    · <a href="../../README.md">English</a>
  </p>
  <p><sub>Windows x64 · macOS（Apple Silicon）· MIT</sub></p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../preview/assets/screenshots/workspace-dark.webp">
    <img src="../../preview/assets/screenshots/workspace-light.webp" width="920" alt="Grok GUI 工作区，包含项目侧栏、全局搜索和对话输入框">
  </picture>
</div>

[下载安装](#下载安装) · [快速上手](#快速上手) · [主要功能](#主要功能) · [键盘快捷键](#键盘快捷键) · [从源码构建](#从源码构建)

## 下载安装

在[最新版发布页](https://github.com/MingChous-jpg/Grok-GUI/releases/latest)下载对应文件，每个发布文件都附有 SHA-256 校验值。

| 平台 | 选择这个文件 | 如何运行 |
| --- | --- | --- |
| Windows x64 · 安装版 | `GrokDesktop-Setup-*-windows-x64.exe` | 运行安装程序，确认 Windows 管理员权限提示，再从开始菜单打开 **Grok GUI**。 |
| Windows x64 · 便携版 | `GrokDesktop-*-windows-x64.exe` | 双击可执行文件即可运行。 |
| macOS · Apple Silicon | `GrokDesktop-*-macos-aarch64` | 使用 `chmod +x` 添加执行权限，再从终端运行。 |

已安装早期 Grok Desktop 的 Windows 用户，可以运行最新安装包原位升级。

## 快速上手

1. **准备 Grok Build CLI。** 已有 `grok` 可直接使用。也可勾选 Windows 安装器里的 **Install Grok CLI**，或参照[官方安装指引](https://github.com/xai-org/grok-build#installing-the-released-binary)。
2. **选择连接方式。** 选择 **登录 Grok CLI**，在浏览器里完成登录。使用第三方供应商时，可以选择 **配置 API 密钥**，无需登录 Grok 账号。之后可在 **设置 → API 配置** 管理供应商。
3. **打开项目。** 在输入区选择项目目录和模型，然后发送第一条消息。

如果应用找不到 `grok`，可在 **设置 → Agent** 指定可执行文件路径。顶栏状态菜单可重新连接，按 `Ctrl+L` 可打开 **运行日志** 查看错误详情。

## 主要功能

| 工作区 | 可以做什么 |
| --- | --- |
| **项目与会话** | 按 `Ctrl+K` 搜索项目、会话和操作。可导入 CLI 会话、置顶或归档，每段会话的草稿和附件独立保存。 |
| **代码审阅** | 跟进流式回复和工具时间线，逐行查看 Diff。可重试回复、从历史消息分叉，也能把会话导出为 Markdown。 |
| **供应商与用量** | 管理 API 供应商，按需同步上游模型，在输入区选择模型及其支持的思考深度。可按模型或供应商查看调用、Token 和估算费用。 |
| **文件与图片** | 支持添加或拖入文件和图片，也可使用 xAI API 密钥调用 Grok Imagine 生成图片。 |
| **外观** | 项目侧栏宽度可调，支持浅色、深色和跟随系统。浅色有水波光影，深色有月光柔晕。环境光可关闭，也可用「减少动态效果」定格。 |

## 键盘快捷键

| 操作 | 快捷键 |
| --- | --- |
| 搜索会话、项目和操作 | `Ctrl+K` 或 `Ctrl+F` |
| 选择一条搜索结果 | `↑` / `↓`，再按 `Enter` |
| 新建对话 / 展开或收起侧栏 | `Ctrl+N` / `Ctrl+B` |
| 运行日志 / 设置 / 帮助 | `Ctrl+L` / `Ctrl+,` / `Ctrl+/` 或 `F1` |
| 放大、缩小或重置字号 | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` |
| 关闭浮层、停止回复或返回对话 | `Esc` |
| 发送消息 | `Enter` 或 `Ctrl+Enter`，以设置为准 |

## 从源码构建

安装 Git 和稳定版 Rust 工具链后，运行以下命令。

```sh
git clone https://github.com/MingChous-jpg/Grok-GUI.git
cd Grok-GUI
cargo run --locked --bin GrokDesktop
cargo test --locked
cargo build --locked --release --bin GrokDesktop
```

构建产物位于 `target/release/GrokDesktop`，Windows 下文件名为 `GrokDesktop.exe`。配置好 Inno Setup 6 后，可通过 `./packaging/build-setup.ps1` 生成安装包。[发版指南](../RELEASE.md)

Grok GUI 是非官方客户端，通过 Agent Client Protocol（ACP）连接本地的 `grok agent stdio` 进程。CLI 登录由 Grok Build 管理。[配置参考](../CONFIGURATION.md)

[源码](https://github.com/MingChous-jpg/Grok-GUI) · [更新日志](../../CHANGELOG.md) · [问题反馈](https://github.com/MingChous-jpg/Grok-GUI/issues) · [MIT 许可证](../../LICENSE)
