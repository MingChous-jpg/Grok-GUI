<p align="center">
  <img src="../../assets/icon.png" alt="" width="72" height="72">
</p>

# Grok GUI

Grok Build 的非官方桌面客户端。打开项目即可与编程 Agent 对话，在同一个窗口里查看执行计划和工具调用。

[English](../../README.md) · **简体中文**

**[下载安装](https://github.com/MingChous-jpg/Grok-GUI/releases/latest)** · [项目官网](https://mingchous-jpg.github.io/Grok-GUI/) · [问题反馈](https://github.com/MingChous-jpg/Grok-GUI/issues)

## 下载

在最新版发布页选择对应的文件。每个下载文件都附有 `.sha256` 校验文件。[最新版下载](https://github.com/MingChous-jpg/Grok-GUI/releases/latest)

| 平台 | 下载文件 | 如何启动 |
| --- | --- | --- |
| Windows x64 · 安装版 | `GrokDesktop-Setup-*-windows-x64.exe` | 运行安装程序，确认 Windows 管理员权限提示，安装后从开始菜单打开 **Grok GUI**。 |
| Windows x64 · 便携版 | `GrokDesktop-*-windows-x64.exe` | 双击下载的可执行文件即可运行。 |
| macOS · Apple Silicon | `GrokDesktop-*-macos-aarch64` | 用 `chmod +x` 给下载的文件添加执行权限，再从终端运行。 |

如果你已安装早期的 Grok Desktop，请从此发布页手动安装一次 Grok GUI。升级后，客户端会从本仓库检查后续更新。

## 连接 CLI 并开始对话

1. **准备 Grok Build CLI。** 已有 `grok` 可以直接使用。首次安装时，可勾选 Windows 安装器里的 **Install Grok CLI**，或按官方指引安装。[Grok Build CLI 安装指引](https://github.com/xai-org/grok-build#installing-the-released-binary)
2. **登录。** 在终端运行 `grok login` 并完成登录。如使用 API 密钥，请在启动 Grok GUI 的环境中设置 `XAI_API_KEY`。
3. **选择项目并发送消息。** 打开 Grok GUI，在输入区选择项目目录和模型，然后发送第一条消息。

如果应用找不到 `grok`，在**设置 → Agent** 中指定可执行文件路径，再点**保存并重连**。平时可通过顶栏状态按钮进入**连接 / 重连**。连接失败时，按 `Ctrl+L` 打开**运行日志**查看错误详情。

## 主要功能

- **管理多个项目。** 会话按项目目录分组，可导入已有 CLI 会话，也可从顶栏搜索会话、项目和常用操作。
- **跟进 Agent 的工作。** 查看流式回复、Markdown 表格和代码块，展开执行计划、思考过程与工具调用。在输入区切换模型、推理强度和权限模式。
- **使用图片。** 对话支持添加或拖入图片。Grok Imagine 通过 xAI Images API 生成图片，可单独输入 API 密钥，也可使用启动时提供的 `XAI_API_KEY`。
- **调整工作区。** 项目侧栏可拖动调整宽度，界面支持简体中文和英文、浅色和深色主题，也可以跟随系统外观。浅色主题可开启水波光影，深色主题可开启月光柔晕。环境光可关闭，开启「减少动态效果」后会定格。
- **查看本地 Agent 状态。** 从顶栏重连或断开，按级别筛选和复制运行日志，或打开内置帮助查看连接指南和快捷键。

## 常用快捷键

| 操作 | 快捷键 |
| --- | --- |
| 搜索会话、项目和操作 | `Ctrl+K` 或 `Ctrl+F` |
| 在搜索结果间移动并打开所选项 | `↑` / `↓`，再按 `Enter` |
| 新建对话 | `Ctrl+N` |
| 展开或收起项目侧栏 | `Ctrl+B` |
| 打开运行日志 | `Ctrl+L` |
| 打开设置 | `Ctrl+,` |
| 打开帮助 | `Ctrl+/` 或 `F1` |
| 放大、缩小或重置界面字号 | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` |
| 关闭浮层、停止回复或返回对话 | `Esc` |
| 发送消息 | `Enter` 或 `Ctrl+Enter`，以设置为准 |

## 从源码构建

安装 Git 和稳定版 Rust 工具链后执行以下命令。

```sh
git clone https://github.com/MingChous-jpg/Grok-GUI.git
cd Grok-GUI
cargo run --locked --bin GrokDesktop
cargo test --locked
cargo build --locked --release --bin GrokDesktop
```

构建产物位于 `target/release/GrokDesktop`，Windows 下文件名为 `GrokDesktop.exe`。在 Windows 上配置好 Inno Setup 6 后，运行 `.\packaging\build-setup.ps1` 即可生成安装包。[发版指南](../RELEASE.md)

Grok GUI 通过 Agent Client Protocol（ACP）与本机的 `grok agent stdio` 进程通信。登录凭据由 Grok Build 管理，桌面设置另有独立的配置文件。[配置参考](../CONFIGURATION.md)

## 许可证

Grok GUI 是由 `MingChous-jpg` 维护的社区项目，使用 MIT 许可证。[LICENSE](../../LICENSE)
