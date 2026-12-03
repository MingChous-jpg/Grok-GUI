<p align="center">
  <img src="assets/icon.png" alt="" width="72" height="72">
</p>

# Grok GUI

An unofficial desktop client for Grok Build. Open a project, chat with the coding agent, and follow its plans and tool calls in one window.

**English** · [简体中文](docs/zh/README.md)

**[Download](https://github.com/MingChous-jpg/Grok-GUI/releases/latest)** · [Website](https://mingchous-jpg.github.io/Grok-GUI/) · [Report an issue](https://github.com/MingChous-jpg/Grok-GUI/issues)

## Download

Pick the asset for your system. Each download has a matching `.sha256` file. [Latest release](https://github.com/MingChous-jpg/Grok-GUI/releases/latest)

| Platform | Release asset | How to open it |
| --- | --- | --- |
| Windows x64 · Installer | `GrokDesktop-Setup-*-windows-x64.exe` | Run Setup, approve the Windows admin prompt, then open **Grok GUI** from Start. |
| Windows x64 · Portable | `GrokDesktop-*-windows-x64.exe` | Run the downloaded executable directly. |
| macOS · Apple Silicon | `GrokDesktop-*-macos-aarch64` | Make the downloaded binary executable with `chmod +x`, then run it from Terminal. |

If you installed an earlier Grok Desktop build, install Grok GUI from this release page once. The updated client checks this repository for future releases.

## Connect and start a chat

1. **Install Grok Build CLI.** If you already have `grok`, reuse it. Otherwise, select **Install Grok CLI** in Windows Setup or use the official install guide. [Grok Build CLI installation](https://github.com/xai-org/grok-build#installing-the-released-binary)
2. **Sign in.** Run `grok login` in a terminal and finish the sign-in flow. For an API key setup, set `XAI_API_KEY` in the environment that launches Grok GUI.
3. **Pick a project and start chatting.** Open Grok GUI, choose a project folder from the composer, then select a model and send your first message.

If the app cannot find `grok`, set its executable path under **Settings → Agent** and choose **Save & reconnect**. To reconnect later, open **Connect / reconnect** from the title-bar status indicator. Use `Ctrl+L` to inspect connection errors in **Runtime logs**.

## What you can do

- **Work across projects.** Group chats by project folder, import existing CLI sessions, or search for chats, projects, and actions from the title bar.
- **Follow the agent as it works.** Read streaming replies, browse Markdown tables and code blocks, and expand plans, reasoning, and tool calls. Choose the model, reasoning effort, and permission mode from the composer.
- **Work with images.** Attach or drag in images for a chat. Grok Imagine generation is available through the xAI Images API and uses a separate API key or the `XAI_API_KEY` supplied at launch.
- **Make the workspace your own.** Resize the project sidebar, switch between English and Simplified Chinese, and choose light, dark, or system appearance. Light mode offers a water caustics effect and dark mode a moonlight glow. You can turn the effects off or freeze them with reduced motion.
- **Inspect the local agent.** Reconnect or disconnect from the title bar, filter and copy runtime logs, or open the built-in Help page for connection steps and shortcuts.

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Search chats, projects, and actions | `Ctrl+K` or `Ctrl+F` |
| Move through search results and open one | `↑` / `↓`, then `Enter` |
| Start a chat | `Ctrl+N` |
| Toggle the project sidebar | `Ctrl+B` |
| Open Runtime logs | `Ctrl+L` |
| Open Settings | `Ctrl+,` |
| Open Help | `Ctrl+/` or `F1` |
| Increase, decrease, or reset UI text size | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` |
| Dismiss a popover, stop a reply, or return to chat | `Esc` |
| Send a message | `Enter` or `Ctrl+Enter`, as set in Settings |

## Build from source

Use these commands with Git and a stable Rust toolchain installed.

```sh
git clone https://github.com/MingChous-jpg/Grok-GUI.git
cd Grok-GUI
cargo run --locked --bin GrokDesktop
cargo test --locked
cargo build --locked --release --bin GrokDesktop
```

The release executable is `target/release/GrokDesktop` (`GrokDesktop.exe` on Windows). On Windows, run `.\packaging\build-setup.ps1` with Inno Setup 6 available to build the installer. [Release guide](docs/RELEASE.md)

Grok GUI starts the local `grok agent stdio` process and communicates over the Agent Client Protocol (ACP). CLI sign-in stays with Grok Build, while desktop settings have their own config file. [Configuration reference](docs/CONFIGURATION.md)

## License

Grok GUI is a community project maintained by `MingChous-jpg` and distributed under the MIT license. [LICENSE](LICENSE)
