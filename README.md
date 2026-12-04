<div align="center">
  <img src="assets/icon.png" width="88" height="88" alt="">
  <h1>Grok GUI</h1>
  <p><strong>A desktop workspace for Grok Build</strong></p>
  <p>Manage project chats, review your agent’s code changes, and track API usage in one window.</p>
  <p>
    <strong><a href="https://github.com/MingChous-jpg/Grok-GUI/releases/latest">Download Grok GUI</a></strong>
    · <a href="https://mingchous-jpg.github.io/Grok-GUI/?lang=en">Website</a>
    · <a href="docs/zh/README.md">简体中文</a>
  </p>
  <p><sub>Windows x64 · macOS Apple Silicon · MIT</sub></p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="preview/assets/screenshots/workspace-dark.webp">
    <img src="preview/assets/screenshots/workspace-light.webp" width="920" alt="Grok GUI workspace with its project sidebar, global search, and chat composer">
  </picture>
</div>

[Download](#download) · [Quick start](#quick-start) · [Features](#features) · [Shortcuts](#keyboard-shortcuts) · [Build from source](#build-from-source)

## Download

Find the builds and their SHA-256 checksums on the [latest release page](https://github.com/MingChous-jpg/Grok-GUI/releases/latest).

| Platform | Choose this file | How to run it |
| --- | --- | --- |
| Windows x64 · Installer | `GrokDesktop-Setup-*-windows-x64.exe` | Run Setup, approve the Windows admin prompt, then open **Grok GUI** from Start. |
| Windows x64 · Portable | `GrokDesktop-*-windows-x64.exe` | Run the executable directly. |
| macOS · Apple Silicon | `GrokDesktop-*-macos-aarch64` | Make the binary executable with `chmod +x`, then run it from Terminal. |

If you have an older Grok Desktop installation, run the latest Windows installer once to upgrade in place.

## Quick start

1. **Get Grok Build CLI.** Reuse an existing `grok` installation, select **Install Grok CLI** in Windows Setup, or follow the [official CLI installation guide](https://github.com/xai-org/grok-build#installing-the-released-binary).
2. **Choose how to connect.** Select **Sign in to Grok CLI** to sign in through your browser, or select **Configure API key** to use an API provider without a Grok account. Edit providers later in **Settings → API configuration**.
3. **Open a project.** Pick a project folder and model in the composer, then send your first message.

If the app cannot find `grok`, set its path in **Settings → Agent**. To retry a connection, use the status menu in the top bar. Press `Ctrl+L` to see the error in **Runtime logs**.

## Features

| Workspace | What you can do |
| --- | --- |
| **Projects and chats** | Search projects, chats, and actions with `Ctrl+K`. Import CLI sessions, manage pinned and archived chats, and keep drafts and attachments separate across chats. |
| **Code review** | Follow streaming replies and tool timelines, review line-by-line diffs, retry or branch from a message, and export conversations as Markdown. |
| **Providers and usage** | Configure API providers and optional upstream model sync. Choose the model and its supported reasoning levels in the composer. Track requests, tokens, and estimated costs by model or provider. |
| **Files and images** | Attach or drag in files and images. Generate images with Grok Imagine using an xAI API key. |
| **Appearance** | Resize the project sidebar and switch between light, dark, or system appearance. Use water caustics in light mode or moonlight in dark mode. Turn ambient light off or freeze it using **Reduced motion**. |

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Search chats, projects, and actions | `Ctrl+K` or `Ctrl+F` |
| Choose a search result | `↑` / `↓`, then `Enter` |
| New chat / Toggle sidebar | `Ctrl+N` / `Ctrl+B` |
| Runtime logs / Settings / Help | `Ctrl+L` / `Ctrl+,` / `Ctrl+/` or `F1` |
| Zoom in, out, or reset | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` |
| Dismiss a popover, stop a reply, or return to chat | `Esc` |
| Send a message | `Enter` or `Ctrl+Enter`, as set in Settings |

## Build from source

With Git and a stable Rust toolchain installed, run:

```sh
git clone https://github.com/MingChous-jpg/Grok-GUI.git
cd Grok-GUI
cargo run --locked --bin GrokDesktop
cargo test --locked
cargo build --locked --release --bin GrokDesktop
```

The binary is `target/release/GrokDesktop` (`GrokDesktop.exe` on Windows). Windows builds can be packaged with Inno Setup 6 and `./packaging/build-setup.ps1`. [Release guide](docs/RELEASE.md)

Grok GUI is an unofficial client that connects to the local `grok agent stdio` process over Agent Client Protocol (ACP). CLI sign-in is handled by Grok Build. [Configuration reference](docs/CONFIGURATION.md)

[Source](https://github.com/MingChous-jpg/Grok-GUI) · [Changelog](CHANGELOG.md) · [Report an issue](https://github.com/MingChous-jpg/Grok-GUI/issues) · [MIT license](LICENSE)
