//! Check for newer app builds via GitHub Releases (`MingChous-jpg/Grok-GUI`).
//!
//! Network runs off the UI thread; results arrive through a channel.

use anyhow::{anyhow, Context, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub const GITHUB_OWNER: &str = "MingChous-jpg";
pub const GITHUB_REPO: &str = "Grok-GUI";
pub const RELEASES_URL: &str = "https://github.com/MingChous-jpg/Grok-GUI/releases";
pub const LATEST_URL: &str = "https://github.com/MingChous-jpg/Grok-GUI/releases/latest";

const API_LATEST: &str = "https://api.github.com/repos/MingChous-jpg/Grok-GUI/releases/latest";
const API_LIST: &str = "https://api.github.com/repos/MingChous-jpg/Grok-GUI/releases?per_page=12";
const USER_AGENT: &str = "GrokGUI-UpdateCheck/0.2 (+https://github.com/MingChous-jpg/Grok-GUI)";

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub name: String,
    pub body: String,
    pub html_url: String,
    pub published_at: String,
    pub asset: Option<DownloadAsset>,
}

#[derive(Debug, Clone)]
pub struct DownloadAsset {
    pub(crate) name: String,
    url: String,
    api_id: Option<u64>,
    size: u64,
    sha256: Option<String>,
}

#[derive(Debug)]
pub enum DownloadStatus {
    Running { bytes: u64, total: u64 },
    Complete(PathBuf),
    Failed(String),
}

#[derive(Debug)]
pub struct UpdateDownload {
    pub name: String,
    pub status: DownloadStatus,
    events: Receiver<DownloadStatus>,
}

impl UpdateDownload {
    pub fn is_running(&self) -> bool {
        matches!(self.status, DownloadStatus::Running { .. })
    }

    pub fn poll(&mut self) {
        while self.is_running() {
            match self.events.try_recv() {
                Ok(status) => self.status = status,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = DownloadStatus::Failed("Download worker stopped.".into());
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum UpdateCheckResult {
    Ok {
        current: String,
        latest: ReleaseInfo,
        newer: bool,
        history: Vec<ReleaseInfo>,
    },
    Err(String),
}

#[derive(Debug, Default)]
pub struct UpdateUiState {
    pub checking: bool,
    pub current: String,
    pub latest: Option<ReleaseInfo>,
    /// True when GitHub latest > current.
    pub update_available: bool,
    pub history: Vec<ReleaseInfo>,
    pub error: Option<String>,
    pub last_checked: Option<Instant>,
    /// Modal with changelog open.
    pub modal_open: bool,
    /// This process already auto-opened the modal once.
    pub auto_prompted: bool,
    /// User picked a history tag to show in the modal (default: latest).
    pub selected_tag: Option<String>,
    pub download: Option<UpdateDownload>,
    dismissed_reminder_tag: Option<String>,
}

impl UpdateUiState {
    pub fn new() -> Self {
        Self {
            current: env!("CARGO_PKG_VERSION").to_string(),
            ..Default::default()
        }
    }

    pub fn selected_release(&self) -> Option<&ReleaseInfo> {
        let tag = self
            .selected_tag
            .as_deref()
            .or_else(|| self.latest.as_ref().map(|r| r.tag.as_str()))?;
        self.history
            .iter()
            .find(|r| r.tag == tag)
            .or(self.latest.as_ref())
    }

    /// Dismissing the dialog keeps the reminder; dismissing the reminder only hides this tag.
    pub fn reminder(&self) -> Option<&ReleaseInfo> {
        self.latest.as_ref().filter(|release| {
            self.update_available && self.dismissed_reminder_tag.as_ref() != Some(&release.tag)
        })
    }

    pub fn dismiss_reminder(&mut self) {
        self.dismissed_reminder_tag = self.latest.as_ref().map(|release| release.tag.clone());
    }

    pub fn start_download(&mut self) {
        if self
            .download
            .as_ref()
            .is_some_and(UpdateDownload::is_running)
        {
            return;
        }
        if let Some(asset) = self.selected_release().and_then(|r| r.asset.clone()) {
            self.download = Some(spawn_download(asset));
        }
    }

    pub fn apply_result(&mut self, res: UpdateCheckResult, dismissed_tag: &str) {
        self.checking = false;
        self.last_checked = Some(Instant::now());
        match res {
            UpdateCheckResult::Ok {
                current,
                latest,
                newer,
                history,
            } => {
                self.current = current;
                self.error = None;
                self.history = history;
                self.update_available = newer;
                self.selected_tag = Some(latest.tag.clone());
                self.latest = Some(latest);
                // Auto-open modal once per process if newer and not dismissed for this tag
                if newer && !self.auto_prompted {
                    let tag = self.latest.as_ref().map(|r| r.tag.as_str()).unwrap_or("");
                    if dismissed_tag.is_empty() || dismissed_tag != tag {
                        self.modal_open = true;
                        self.auto_prompted = true;
                    }
                }
            }
            UpdateCheckResult::Err(e) => {
                self.error = Some(e);
            }
        }
    }
}

/// Channel for background checks.
pub fn channel() -> (Sender<UpdateCheckResult>, Receiver<UpdateCheckResult>) {
    mpsc::channel()
}

/// Spawn a background check (latest + recent history).
///
/// Set env `GROK_DEMO_UPDATE=1` to inject a fake newer release (for UI preview
/// when GitHub has no Releases yet).
pub fn spawn_check(tx: Sender<UpdateCheckResult>, current: String) {
    thread::Builder::new()
        .name("update-check".into())
        .spawn(move || {
            let res = if std::env::var_os("GROK_DEMO_UPDATE").is_some() {
                demo_update_result(&current)
            } else {
                match fetch_updates(&current) {
                    Ok((latest, history, newer)) => UpdateCheckResult::Ok {
                        current,
                        latest,
                        newer,
                        history,
                    },
                    Err(e) => UpdateCheckResult::Err(format!("{e:#}")),
                }
            };
            let _ = tx.send(res);
        })
        .ok();
}

/// Local-only fake release so the modal / corner badge can be previewed.
fn demo_update_result(current: &str) -> UpdateCheckResult {
    let latest = ReleaseInfo {
        tag: "v0.3.0".into(),
        name: "Grok GUI 0.3.0".into(),
        body: "\
## What's new / 更新内容

### UI
- System title bar shows app version (`Grok  vX.Y.Z`)
- Bottom-left update badge when a newer build is available
- Changelog modal: download / later (badge stays after Later)

### Updates
- Checks GitHub Releases (`MingChous-jpg/Grok-GUI`)
- Prefers Windows `Setup.exe` asset when present

### Notes
- This is a **local demo** release (`GROK_DEMO_UPDATE=1`)
- Real checks use the public Releases API
"
        .into(),
        html_url: LATEST_URL.into(),
        published_at: "2026-07-25T00:00:00Z".into(),
        asset: None,
    };
    let older = ReleaseInfo {
        tag: format!("v{current}"),
        name: format!("Grok GUI {current}"),
        body: "Previous release (demo history).\n\n- Baseline build for update UI preview".into(),
        html_url: RELEASES_URL.into(),
        published_at: "2026-07-01T00:00:00Z".into(),
        asset: None,
    };
    UpdateCheckResult::Ok {
        current: current.to_string(),
        latest: latest.clone(),
        newer: true,
        history: vec![latest, older],
    }
}

fn fetch_updates(current: &str) -> Result<(ReleaseInfo, Vec<ReleaseInfo>, bool)> {
    let latest_raw = http_get_json(API_LATEST)?;
    let latest = parse_release(&latest_raw)?;
    let list_raw = http_get_json(API_LIST).unwrap_or_else(|_| serde_json::json!([]));
    let mut history = Vec::new();
    if let Some(arr) = list_raw.as_array() {
        for item in arr {
            if let Ok(r) = parse_release(item) {
                // skip drafts/prereleases already filtered if API default
                if item.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
                    continue;
                }
                history.push(r);
            }
        }
    }
    if history.is_empty() {
        history.push(latest.clone());
    }
    let newer = is_newer(&latest.tag, current);
    Ok((latest, history, newer))
}

fn http_get_json(url: &str) -> Result<serde_json::Value> {
    // Prefer ureq if linked; fall back to blocking via std + minimal HTTP is painful.
    // Use `ehttp` is async callback; use std::process curl as last resort.
    // Direct: ureq is already in tree; declare in Cargo.toml.
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(12))
        .user_agent(USER_AGENT)
        .build();
    let resp = agent
        .get(url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .with_context(|| format!("GET {url}"))?;
    if !(200..300).contains(&resp.status()) {
        return Err(anyhow!("GitHub API HTTP {}", resp.status()));
    }
    let v: serde_json::Value = resp.into_json().context("parse JSON")?;
    Ok(v)
}

fn parse_release(v: &serde_json::Value) -> Result<ReleaseInfo> {
    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .ok_or_else(|| anyhow!("missing tag_name"))?
        .to_string();
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .unwrap_or(tag.as_str())
        .to_string();
    let body = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let html_url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .unwrap_or(RELEASES_URL)
        .to_string();
    let published_at = v
        .get("published_at")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();

    let asset = v
        .get("assets")
        .and_then(|assets| assets.as_array())
        .and_then(|assets| {
            select_asset(&tag, assets, std::env::consts::OS, std::env::consts::ARCH)
        });

    Ok(ReleaseInfo {
        tag,
        name,
        body,
        html_url,
        published_at,
        asset,
    })
}

#[cfg(test)]
pub(crate) fn fixture_release() -> ReleaseInfo {
    let mut release = parse_release(&serde_json::json!({
        "tag_name": "v9.0.0",
        "name": "Fixture release",
    }))
    .unwrap();
    release.asset = Some(DownloadAsset {
        name: "GrokDesktop-Setup-9.0.0-windows-x64.exe".into(),
        url: "https://example.invalid".into(),
        api_id: None,
        size: 16,
        sha256: None,
    });
    release
}

fn select_asset(
    tag: &str,
    assets: &[serde_json::Value],
    os: &str,
    arch: &str,
) -> Option<DownloadAsset> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    if version.is_empty()
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
    {
        return None;
    }
    let names = match (os, arch) {
        ("windows", "x86_64") => vec![
            format!("GrokDesktop-Setup-{version}-windows-x64.exe"),
            format!("GrokDesktop-{version}-windows-x64.exe"),
        ],
        ("macos", "aarch64" | "x86_64") => vec![format!("GrokDesktop-{version}-macos-{arch}")],
        _ => return None,
    };
    names.into_iter().find_map(|name| {
        let asset = assets
            .iter()
            .find(|a| a["name"].as_str() == Some(name.as_str()))?;
        let size = asset["size"].as_u64().filter(|size| *size > 0)?;
        let mut url = url::Url::parse(RELEASES_URL).ok()?;
        url.path_segments_mut()
            .ok()?
            .extend(["download", tag, &name]);
        let sha256 = match asset["digest"].as_str() {
            Some(digest) => {
                let hash = digest.strip_prefix("sha256:")?;
                if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                Some(hash.to_ascii_lowercase())
            }
            None => None,
        };
        Some(DownloadAsset {
            name,
            url: url.into(),
            api_id: asset["id"].as_u64().filter(|id| *id > 0),
            size,
            sha256,
        })
    })
}

fn spawn_download(asset: DownloadAsset) -> UpdateDownload {
    let (tx, events) = mpsc::channel();
    let name = asset.name.clone();
    let mut status = DownloadStatus::Running {
        bytes: 0,
        total: asset.size,
    };
    if let Err(error) = thread::Builder::new()
        .name("update-download".into())
        .spawn(move || {
            let result = (|| {
                let folder = dirs::download_dir()
                    .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
                    .context("Cannot locate the Downloads folder")?;
                let agent = ureq::AgentBuilder::new()
                    .user_agent(USER_AGENT)
                    .https_only(true)
                    .try_proxy_from_env(true)
                    .timeout_connect(Duration::from_secs(12))
                    .timeout_read(Duration::from_secs(20))
                    .build();
                let mut last_report = Instant::now();
                download_asset(&agent, &asset, &folder, |bytes| {
                    if last_report.elapsed() >= Duration::from_millis(100) {
                        let _ = tx.send(DownloadStatus::Running {
                            bytes,
                            total: asset.size,
                        });
                        last_report = Instant::now();
                    }
                })
            })();
            let _ = tx.send(match result {
                Ok(path) => DownloadStatus::Complete(path),
                Err(error) => DownloadStatus::Failed(format!("{error:#}")),
            });
        })
    {
        status = DownloadStatus::Failed(error.to_string());
    }
    UpdateDownload {
        name,
        status,
        events,
    }
}

fn download_asset(
    agent: &ureq::Agent,
    asset: &DownloadAsset,
    folder: &Path,
    mut progress: impl FnMut(u64),
) -> Result<PathBuf> {
    let open = |url| -> Result<ureq::Response> {
        let response = agent
            .get(url)
            .set("Accept", "application/octet-stream")
            .call()
            .context("GitHub download failed")?;
        anyhow::ensure!(response.status() == 200, "Unexpected download response");
        anyhow::ensure!(
            !response.header("Content-Type").is_some_and(|value| {
                value.starts_with("text/html") || value.starts_with("application/json")
            }),
            "GitHub did not return the update file"
        );
        Ok(response)
    };
    let response = if let Some(id) = asset.api_id {
        let api = format!(
            "https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/assets/{id}"
        );
        open(&api).or_else(|api_error| {
            open(&asset.url).with_context(|| format!("Release asset API: {api_error:#}"))
        })?
    } else {
        open(&asset.url)?
    };
    std::fs::create_dir_all(folder).context("Cannot create the Downloads folder")?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".grok-update-")
        .suffix(".part")
        .tempfile_in(folder)
        .context("Cannot create the update file")?;
    let mut reader = response.into_reader();
    let mut sha = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0; 64 * 1024];
    let mut bytes = 0_u64;
    loop {
        let n = reader.read(&mut buffer).context("Download interrupted")?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        anyhow::ensure!(
            bytes <= asset.size,
            "The download exceeds the published file size"
        );
        temporary
            .write_all(&buffer[..n])
            .context("Cannot write the update file")?;
        sha.update(&buffer[..n]);
        progress(bytes);
    }
    anyhow::ensure!(bytes == asset.size, "The downloaded file is incomplete");
    if let Some(expected) = &asset.sha256 {
        let actual = sha
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        anyhow::ensure!(
            &actual == expected,
            "The update's SHA-256 checksum does not match"
        );
    }
    // Keep any earlier download, and only make the installer visible under its final name
    // once it has passed verification.
    for index in 0..1000 {
        let path = if index == 0 {
            folder.join(&asset.name)
        } else if let Some(stem) = asset.name.strip_suffix(".exe") {
            folder.join(format!("{stem} ({index}).exe"))
        } else {
            folder.join(format!("{} ({index})", asset.name))
        };
        match temporary.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temporary = error.file;
            }
            Err(error) => return Err(error.error).context("Cannot save the downloaded update"),
        }
    }
    Err(anyhow!("Too many files with the same download name"))
}

pub fn open_download_folder(path: &Path) {
    if let Some(folder) = path.parent() {
        let opener = if cfg!(windows) {
            "explorer.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let _ = crate::spawn_util::command(opener).arg(folder).spawn();
    }
}

/// Compare semver-ish tags: `v1.2.3` / `1.2.3` / `1.2.3-beta` (pre-release < same numbers without pre).
pub fn is_newer(remote_tag: &str, local: &str) -> bool {
    match (parse_semver(remote_tag), parse_semver(local)) {
        (Some(r), Some(l)) => r > l,
        _ => {
            let r = remote_tag.trim().trim_start_matches('v');
            let l = local.trim().trim_start_matches('v');
            r != l && !r.is_empty()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    /// 0 = release, 1 = has prerelease suffix (sorts lower than plain when equal numbers via inverse)
    pre: u8,
}

fn parse_semver(s: &str) -> Option<SemVer> {
    let s = s.trim().trim_start_matches('v');
    if s.is_empty() {
        return None;
    }
    let (num, pre) = match s.split_once('-') {
        Some((n, _)) => (n, 1u8),
        None => (s, 0u8),
    };
    let mut parts = num.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().unwrap_or(0);
    let patch = parts.next().unwrap_or("0").parse().unwrap_or(0);
    // pre=0 is final; pre=1 is prerelease → final should win for same numbers.
    // Ord: (1,0,0,0) > (1,0,0,1) if we invert pre in comparison.
    // Store pre_inv: final=1, pre=0 so final > pre
    Some(SemVer {
        major,
        minor,
        patch,
        pre: 1 - pre,
    })
}

/// Open a URL in the default browser (best-effort, no console flash).
pub fn open_url(url: &str) {
    crate::spawn_util::open_url(url);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_newer() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "v0.2.0"));
        assert!(is_newer("1.0.0", "0.9.9"));
    }

    #[test]
    fn asset_selection_prefers_setup_and_matches_platform() {
        let assets = serde_json::json!([
            {"name":"GrokDesktop-9.0.0-windows-x64.exe","size":256},
            {"name":"GrokDesktop-Setup-9.0.0-windows-x64.exe","size":128},
            {"name":"GrokDesktop-9.0.0-macos-aarch64","size":512},
            {"name":"GrokDesktop-Setup-9.0.0-windows-x64.exe.sha256","size":80}
        ]);
        let assets = assets.as_array().unwrap();
        let setup = select_asset("v9.0.0", assets, "windows", "x86_64").unwrap();
        assert_eq!(setup.size, 128);
        assert_eq!(
            setup.url,
            format!("{RELEASES_URL}/download/v9.0.0/{}", setup.name)
        );
        assert_eq!(
            select_asset("v9.0.0", assets, "macos", "aarch64")
                .unwrap()
                .size,
            512
        );
        assert!(select_asset("v9.0.0", assets, "macos", "x86_64").is_none());
    }

    #[test]
    fn download_stream_verified_or_removed_without_overwriting() {
        use std::io::{BufRead, BufReader};
        let body = b"fixture update bytes";
        let checksum = ring::digest::digest(&ring::digest::SHA256, body);
        let mut asset = fixture_release().asset.unwrap();
        asset.size = body.len() as u64;
        asset.sha256 = Some(
            checksum
                .as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        );
        let dir = tempfile::tempdir().unwrap();
        let previous = dir.path().join(&asset.name);
        std::fs::write(&previous, b"existing download").unwrap();
        let agent = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .timeout(Duration::from_secs(3))
            .build();

        for (payload, valid) in [
            (&body[..], true),
            (b"fixture wrong bytes!", false),
            (&body[..5], false),
        ] {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            asset.url = format!("http://{}/asset", listener.local_addr().unwrap());
            let server = thread::spawn(move || {
                let (mut conn, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&conn);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
                    line.clear();
                }
                write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                conn.write_all(payload).unwrap();
            });
            let mut bytes = 0;
            let result = download_asset(&agent, &asset, dir.path(), |count| bytes = count);
            server.join().unwrap();
            if valid {
                let downloaded = result.unwrap();
                assert_ne!(downloaded, previous);
                assert_eq!(std::fs::read(downloaded).unwrap(), body);
                assert_eq!(bytes, asset.size);
            } else {
                assert!(result.is_err());
            }
            assert_eq!(std::fs::read(&previous).unwrap(), b"existing download");
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        }
    }
}
