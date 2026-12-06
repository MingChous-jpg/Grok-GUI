# Changelog

All notable changes to **Grok GUI** (`MingChous-jpg/Grok-GUI`) are documented here.

## [0.3.7] — 2026-12-06

- Align highlighted inline code with the surrounding chat text in both themes and at different display scales.
- Align plan cards with the reply column. Keep progress on the right and align wrapped task text with its first line.

## [0.3.6] — 2026-12-05

- Move the update reminder above the Agent status in the expanded sidebar. When the sidebar is collapsed, open the reminder from its own toolbar icon. The Settings button stays visible, and the reminder can be dismissed.
- Keep the update dialog title and action buttons visible in small windows. The release notes and version history scroll independently.
- Download updates directly to the Downloads folder, with progress, integrity checks, and retry. The app does not launch the downloaded installer.

## [0.3.5] — 2026-12-05

- Keep tool permission dialogs within the window. Long commands and additional choices scroll independently, while the primary actions stay visible.
- Add optional per-chat system prompt templates under Settings → Labs. Choose a preset or a saved template from the new chat’s `+` menu.
- Import `.md` and `.txt` files into the custom prompt editor for review before saving.

## [0.3.4] — 2026-12-04

- Align the model name and provider badge in the composer.
- Display user messages as right-aligned rounded bubbles without avatars. Short messages fit their text and long messages wrap. Edit, copy, and fork actions remain available.
- Respect the auto-connect preference at startup and during scheduled CLI readiness checks. Manual connect and disconnect remain available.
- Center the Chinese welcome heading and keep the Usage chart’s legend markers with their labels in narrow windows.

## [0.3.3] — 2026-12-03

- Keep the Settings sidebar visible and move API configuration into Settings. Providers can opt in to syncing upstream models.
- Estimate supported Grok requests using official token rates and the provider multiplier.
- Fix the Usage page freezing and the Windows tray Quit action.
- Use each Grok model's supported reasoning levels automatically. The thinking-depth picker now lives at the bottom of the model menu, with the default model behavior selected automatically.

## [0.3.2] — 2026-12-03
- Fixed the first-run sign-in guide becoming dim and unclickable after clicking outside the card. Login errors now appear inside the guide.
- Use the Windows manual proxy for browser sign-in and reconnect after Grok CLI saves the new credentials.
- Set up and connect to an API provider directly from the welcome screen without a Grok account.
- Fix sending and resuming conversations in Always Approve and Auto mode with Grok CLI 1.0.100.
- Show temporary provider outages with their HTTP status and identify the failed CLI operation for other request errors.
- Expanded the Usage detail table to fill the card, added right padding to the cost column, and centered the responsive heatmap grid in the 30-day and month views.

## [0.3.1] — 2026-12-03

- Read balances, quotas, and billing multipliers from compatible providers, including Sub2API and New API. Show the source and retain local estimates when upstream data is unavailable.
- Recover undersized saved windows on Windows and display a native error dialog if startup fails.
- Run Grok CLI in the background and open sign-in in the browser without a console window.

## [0.3.0] — 2026-12-03

- Added custom providers, model switching, and a usage dashboard for requests, tokens, and estimated costs.
- Added file context, per-chat drafts, unread and activity indicators, and chat management actions.
- Added tool timelines, diff review, message retry and branching, and Markdown export.

## [0.2.2] — 2026-12-03

- First Grok GUI release under MingChous-jpg, with downloads and desktop update checks served by the new repository.
- Carries forward the redesigned desktop, GPU ambient light, full-page logs and help, and optional Grok CLI installation.
- Keeps the Windows installer identity, window placement, and local app data for existing installations.

## [0.2.0] — 2026-12-02

### Changed
- Rounded the desktop, taskbar, and tray icons.
- Added a dedicated runtime logs page with severity filters and copy and clear actions.
- Updated the desktop layout, settings, and optional light and dark ambient backgrounds.

## [0.1.8] — 2026-08-07

### Added
- **Dynamic slash palette** merges host commands with agent `available_commands_update` (CLI tools such as `/usage`, `/goal`, workflows)
- **`x.ai/ask_user_question` modal** — structured single/multi-select answers, plan-mode Chat/Skip, dismiss
- **Usage chip** in the composer bar (context tokens + refresh via `/usage`)
- **Announcement banner** from `_x.ai/announcements/update` (dismissible per id)

### Notes
- Requires Grok Build CLI 1.0+ for full behavior

## [0.1.7] — 2026-08-07

### Added
- **Auto** permission mode (`session/set_mode` id `auto`) in the Shift+Tab cycle and mode picker — aligned with Grok CLI 1.0
- Slash commands: `/auto`, `/workflow` (plus existing `/goal`, `/plan`)
- ACP `authenticate` with `cached_token` after `initialize` (graceful if it fails)
- Live model catalog from `_x.ai/models/update` and `session/new` models payload
- `session/new` `_meta.yoloMode` / `_meta.autoMode` per CLI 1.0 ACP docs

### Changed
- Agent version now reads CLI 1.0 `_meta.agentVersion` when top-level `agentInfo` is absent
- Mode cycle is **Normal → Auto → Plan → Always-Approve**
- Switching modes also writes `[ui].permission_mode` in `~/.grok/config.toml` when present

### Notes
- Compatible with **Grok Build CLI 1.0.0**; core ACP chat path remains `grok agent stdio`
- Install with **`GrokDesktop-Setup-0.1.7-windows-x64.exe`** when published

## [0.1.6] — 2026-07-29

### Added
- In-app **Share Grok Desktop** dialog from the sidebar and Settings → About
- Localized share copy with project homepage and latest Windows download links

### Fixed
- Logging in after the desktop agent has started now restarts the agent so it loads the new Grok CLI credentials
- Runtime `Authentication required` responses now trigger a safe reconnect or return the client to the login guide instead of leaving chat unusable
- The Windows executable now embeds the Grok application icon, so installed taskbar and shortcut entries no longer fall back to the generic window icon

### Notes
- Install with **`GrokDesktop-Setup-0.1.6-windows-x64.exe`** to upgrade the existing per-user installation

## [0.1.5] — 2026-07-29

### Fixed
- Windows upgrades now stop the existing Grok Desktop process tree before replacing files
- The installer no longer gets stuck when the running app turns a close request into **Hide to tray**
- The active `grok agent` child process is also stopped during upgrade, preventing an orphaned tray/session process

### Notes
- Install with **`GrokDesktop-Setup-0.1.5-windows-x64.exe`**; it upgrades the existing per-user installation in place

## [0.1.4] — 2026-07-29

### Added
- Codex-style new-chat workspace: choose a project, compose the first request, then create the real CLI session
- Grok CLI mode selector in the composer: **Normal → Plan → Always-Approve**, including `Shift+Tab`
- Grok Imagine image generation through the official xAI Images API with session-only API-key handling
- System-language detection with an explicit manual language override
- First-run checks for Grok CLI installation and CLI login state

### Changed
- Reworked the chat page, composer, dialogs, message/tool rendering, light/dark themes, and responsive layout
- Moved model, reasoning effort, workspace, attachments, and execution mode into a clearer composer workflow
- Updated product wording to describe Grok Desktop as a visual client for Grok CLI, without requiring terminal interaction after setup

### Fixed
- Existing-session prompts are hard-bound to the selected session and no longer silently create or run in another conversation
- Historical replay and stale-session events can no longer prematurely mark a live turn complete
- A real Stop control remains visible while the ACP prompt is active and sends `session/cancel`
- Reconnects and app exit now clean up superseded `grok agent` child processes
- Tray **Quit** exits the application instead of leaving an uncloseable tray process
- Image-generation and other dialogs can be closed via title close, Cancel, backdrop click, or `Esc`

### Notes
- Install with **`GrokDesktop-Setup-0.1.4-windows-x64.exe`** for Desktop + Start Menu shortcuts

## [0.1.3] — 2026-07-25

### Added
- **Skills** manager in Settings: list/search/filter, enable/disable (`[skills].disabled`), open file/folder
- **System tray**: show/hide/quit; optional close-to-tray (X hides instead of quit)
- **Desktop notifications** when an agent turn finishes (optional: only when window is in background)

### Fixed
- Composer input no longer grows without bound; capped height with internal scroll (attachments strip capped too)

### Notes
- Install with **`GrokDesktop-Setup-0.1.3-windows-x64.exe`** for Desktop + Start Menu shortcuts

## [0.1.2] — 2026-07-25

### Fixed
- **Windows Setup**: real per-user install to `%LOCALAPPDATA%\Programs\Grok Desktop\`, always creates Desktop + Start Menu shortcuts and an Add/Remove Programs entry
- **Console flash**: opening Settings / probing CLI / opening links no longer flashes a black terminal window (`CREATE_NO_WINDOW` + `ShellExecuteW`)

### Notes
- Download **`GrokDesktop-Setup-*-windows-x64.exe`** for install (not the portable single-file `.exe`)

## [0.1.1] — 2026-07-25

### Added
- In-app update checks via GitHub Releases
- Formal changelog modal: download / later; corner badge stays after “Later”
- Bottom-left update reminder when a newer build is available
- Settings → About: check updates, open releases, startup check toggle
- OS title bar shows app version (`Grok  vX.Y.Z`)

### Notes
- Primary Windows asset: `GrokDesktop-Setup-<ver>-windows-x64.exe`
- Demo override for local UI preview: `GROK_DEMO_UPDATE=1` (not used in release builds)

## [0.1.0] — 2026-07-24

### Added
- Native desktop shell over `grok agent stdio` (ACP)
- Streaming chat, thoughts, tools, plans
- App-owned session index + CLI import / archive
- Settings: model, effort, cwd, profile, language (**en** / **zh**)
- Image paste / attach / drag-drop
- Windows packaging scripts (`packaging/`)
- CI (Linux test, Windows + macOS release builds)
- Release workflow: versioned zips on GitHub Releases
- Landing page (`preview/`) + bilingual docs

### Notes
- Unofficial client; auth and tools remain with the official Grok CLI.
