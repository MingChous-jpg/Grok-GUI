# Grok GUI

**Unofficial** native desktop client for the official [Grok Build CLI](https://github.com/xai-org/grok-build) (`grok agent stdio` · ACP).

> Maintained by [MingChous-jpg](https://github.com/MingChous-jpg). Distributed under the [MIT license](LICENSE).
>
> Not affiliated with xAI. “Grok” is a trademark of xAI. This project is a community GUI shell over the published CLI.

```
┌─────────────────┐     ACP JSON-RPC      ┌──────────────────────┐
│  Grok GUI   │ ───────────────────►  │  grok agent stdio    │
│  (this app)     │ ◄───────────────────  │  (official CLI)      │
└─────────────────┘   session/update      └──────────────────────┘
```

| | |
|--|--|
| **Repo** | [`MingChous-jpg/Grok-GUI`](https://github.com/MingChous-jpg/Grok-GUI) (**public**) |
| **UI language** | Follows the operating system by default · English · 中文 |
| **中文文档** | [docs/zh/README.md](docs/zh/README.md) |
| **Download** | **[Releases](https://github.com/MingChous-jpg/Grok-GUI/releases)** — `Setup.exe` installer |
| **How to cut a release** | [docs/RELEASE.md](docs/RELEASE.md) |
| **Config reference** | [docs/CONFIGURATION.md](docs/CONFIGURATION.md) |
| **What not to upload** | [docs/REPO_HYGIENE.md](docs/REPO_HYGIENE.md) |
| **Landing page** | https://mingchous-jpg.github.io/Grok-GUI/ · source [preview/](preview/) |

## Screenshots

<p align="center">
  <img src="docs/screenshots/home-en.png" alt="Grok GUI — English UI" width="900" />
</p>

<p align="center">
  <em>English UI · light mode · empty chat with suggestion chips</em>
</p>

<p align="center">
  <img src="docs/screenshots/home-zh.png" alt="Grok GUI — Chinese UI" width="900" />
</p>

<p align="center">
  <em>中文界面 · 日间模式 · 空会话与快捷入口</em>
</p>

More images live under [`docs/screenshots/`](docs/screenshots/).

## Download (end users)

1. Open **[Releases](https://github.com/MingChous-jpg/Grok-GUI/releases)**
2. Pick a version  
3. **Windows (recommended):** download  
   **`GrokDesktop-Setup-<ver>-windows-x64.exe`**  
   → double-click → Install (no zip, no unpack)  
4. Or **portable:** `GrokDesktop-<ver>-windows-x64.exe` (single file, run directly)  
5. **macOS:** `GrokDesktop-<ver>-macos-*` (single binary)  
6. Launch the app. The Windows installer can optionally install the CLI. The app detects the CLI and sign-in state, then offers `grok login` when needed.

```powershell
# Windows
irm https://x.ai/cli/install.ps1 | iex
grok login
```

```bash
# macOS / Linux
curl -fsSL https://x.ai/cli/install.sh | bash
grok login
```

## Features

| Area | Notes |
|------|--------|
| Agent | Manages `grok agent stdio` |
| Chat | Streaming replies, thoughts, tools, plans |
| Sessions | App-owned index + import from CLI `~/.grok/sessions` |
| Model / cwd | Top bar + settings |
| Permissions | Always-approve or interactive |
| Images | Paste / attach / drag-drop as ACP image blocks; Grok Imagine generation through the xAI Images API |
| First run | Blocking readiness guide for CLI install and `grok login` |
| CLI install | One-click install from the first-run guide or settings (Windows) |
| Config map | Settings write `~/.grok/config.toml` carefully |

## Requirements

1. [Grok Build CLI](https://x.ai/cli)  
2. `grok login` once  
3. Rust toolchain **only if building from source**

## Grok Imagine image generation

Grok Build CLI does not currently expose an image-generation subcommand. Grok GUI calls the official xAI Images API directly:

- Endpoint: `POST https://api.x.ai/v1/images/generations`
- Model: `grok-imagine-image-quality`
- API key: create one at [xAI Console](https://console.x.ai)
- Billing: xAI API usage is separate from Grok / Grok Build subscription billing
- Secret handling: the key entered in Grok GUI is kept in process memory for the current app session only; it is not written to `config.json` or logs

Generated images are downloaded immediately (API URLs are temporary), saved under the app attachment directory, and added to the current composer.

## Build from source

```bash
git clone https://github.com/MingChous-jpg/Grok-GUI.git
cd Grok-GUI
cargo run --bin GrokDesktop
cargo test --test core_logic
cargo build --release
# → target/release/GrokDesktop(.exe)
```

Windows packaging:

```powershell
.\packaging\build-setup.ps1
# → dist\GrokDesktop-Setup-<ver>-windows-x64.exe
```

## CI & releases

| Workflow | Trigger | Output |
|----------|---------|--------|
| **CI** | push / PR | Tests + build check |
| **Release** | tag `v*.*.*` or manual | **GitHub Release** with Windows Setup, portable EXE, and macOS binary |
| **Pages** | `preview/**` | Static landing (enable Pages in settings) |

**Publish a version:** Commit matching versions in `Cargo.toml` and `Cargo.lock` first.

```bash
git tag v0.2.3
git push origin v0.2.3
# or: Actions → Release → Run workflow → version 0.2.3
```

See [docs/RELEASE.md](docs/RELEASE.md).

## Configuration

User settings live **outside the repo** (`%APPDATA%\GrokApp\config.json`).  
Auth lives in **`~/.grok/auth.json`** (CLI). Never commit secrets.  

Defaults (model list, install URL, etc.) are documented in [docs/CONFIGURATION.md](docs/CONFIGURATION.md).

## Topics / keywords

`grok` · `grok-app` · `grok-desktop` · `GrokDesktop` · `xai` · `ACP` · `agent-client-protocol` · `rust` · `egui` · `eframe` · `desktop` · `ai-agent` · `coding-agent` · `cli` · `stdio` · `Grok-GUI`

## License

MIT — see [LICENSE](LICENSE).
