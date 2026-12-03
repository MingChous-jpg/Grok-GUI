# Releases — one-click Windows installer

## What users download

| File | Use |
|------|-----|
| **`GrokDesktop-Setup-<ver>-windows-x64.exe`** | **Primary** — download → double-click → Install (no zip) |
| `GrokDesktop-<ver>-windows-x64.exe` | Portable single file (run without installing) |
| `GrokDesktop-<ver>-macos-*` | macOS single binary (no zip) |
| `*.sha256` | Checksums |

Open: **GitHub → [Releases](https://github.com/MingChous-jpg/Grok-GUI/releases)**

## Install (Windows end user)

1. Download **`GrokDesktop-Setup-…-windows-x64.exe`**
2. Double-click → Next → Install  
   - Requires administrator approval. Setup can optionally install Grok CLI or reuse one already installed.
   - Start Menu shortcut created
3. One-time CLI:

```powershell
irm https://x.ai/cli/install.ps1 | iex
grok login
```

## Cut a release (maintainer)

### Tag

```bash
git tag v0.2.3
git push origin v0.2.3
```

### Or Actions UI

**Actions → Release → Run workflow** → version `0.2.3`

Wait until green → open **Releases** → Setup.exe is attached.

## Local Setup.exe (Windows machine with Inno Setup)

```powershell
# Install Inno Setup 6 once: https://jrsoftware.org/isinfo.php
.\packaging\build-setup.ps1
# → dist\GrokDesktop-Setup-<version>-windows-x64.exe
# → dist\GrokDesktop-<version>-windows-x64.exe  (portable)
```

## CI overview

| Workflow | Trigger | Output |
|----------|---------|--------|
| **CI** | push / PR | Tests (smoke artifacts, short retention) |
| **Release** | tag `v*` / manual | **Setup.exe + portable .exe** on Releases |
| **Pages** | `preview/**` | Landing page |

## Versioning

- Example tag `v0.2.3`.
- Update `Cargo.toml` and `Cargo.lock` and commit them before creating the matching tag.
- Changelog: [CHANGELOG.md](../CHANGELOG.md)
