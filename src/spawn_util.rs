//! Process helpers — never flash a console window on Windows GUI builds.

use std::ffi::OsStr;
use std::process::{Command, Stdio};

/// `CREATE_NO_WINDOW` — child gets no console (no black flash).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Build a `Command` that will not open a console window on Windows.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Same as [`command`], with stdin/stdout/stderr defaults for short probes.
pub fn command_piped(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = command(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

pub(crate) fn grok_login_command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = command(program);
    cmd.args(["login", "--oauth"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    windows_login_proxy::apply(&mut cmd);
    cmd
}

#[cfg(windows)]
mod windows_login_proxy {
    use std::process::Command;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Globalization::lstrlenW;
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpGetIEProxyConfigForCurrentUser, WINHTTP_CURRENT_USER_IE_PROXY_CONFIG,
    };

    pub(super) fn apply(cmd: &mut Command) {
        if ["HTTPS_PROXY", "ALL_PROXY"]
            .iter()
            .any(|name| std::env::var(name).is_ok_and(|value| !value.trim().is_empty()))
        {
            return;
        }

        let (servers, bypass) = current_user_proxy();
        if let Some(proxy) = https_proxy(&servers) {
            cmd.env("HTTPS_PROXY", proxy.as_str());
            let inherited = std::env::var("NO_PROXY").unwrap_or_default();
            let exclusions = inherited
                .split(',')
                .chain(bypass.split(';').filter_map(|entry| {
                    let entry = entry.trim();
                    // WinHTTP uses "*.domain"; the CLI's no-proxy syntax uses ".domain".
                    let domain = entry.strip_prefix('*').unwrap_or(entry);
                    (!domain.contains(['*', '?', '<', '>']) && (!domain.is_empty() || entry == "*"))
                        .then_some(if entry == "*" { entry } else { domain })
                }))
                .chain(["localhost", "127.0.0.1", "::1"])
                .filter(|entry| !entry.trim().is_empty())
                .collect::<Vec<_>>()
                .join(",");
            cmd.env("NO_PROXY", exclusions);
        }
    }

    fn current_user_proxy() -> (String, String) {
        unsafe fn take_string(ptr: *mut u16) -> String {
            if ptr.is_null() {
                return String::new();
            }
            let value =
                String::from_utf16_lossy(std::slice::from_raw_parts(ptr, lstrlenW(ptr) as usize));
            GlobalFree(ptr.cast());
            value
        }

        // The three allocated strings belong to the caller even if only two are used.
        unsafe {
            let mut config: WINHTTP_CURRENT_USER_IE_PROXY_CONFIG = std::mem::zeroed();
            if WinHttpGetIEProxyConfigForCurrentUser(&mut config) == 0 {
                return Default::default();
            }
            let servers = take_string(config.lpszProxy);
            let bypass = take_string(config.lpszProxyBypass);
            if !config.lpszAutoConfigUrl.is_null() {
                GlobalFree(config.lpszAutoConfigUrl.cast());
            }
            (servers, bypass)
        }
    }

    fn https_proxy(servers: &str) -> Option<url::Url> {
        let server = if servers.contains('=') {
            servers.split(';').find_map(|entry| {
                let (protocol, address) = entry.split_once('=')?;
                protocol
                    .trim()
                    .eq_ignore_ascii_case("https")
                    .then_some(address.trim())
            })?
        } else {
            servers.trim()
        };
        let url = if server.contains("://") {
            url::Url::parse(server).ok()?
        } else {
            url::Url::parse(&format!("http://{server}")).ok()?
        };
        (matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none())
        .then_some(url)
    }

    #[cfg(test)]
    #[test]
    fn windows_manual_proxy_is_used_for_https_only_when_applicable() {
        assert_eq!(
            https_proxy("127.0.0.1:7890").unwrap().as_str(),
            "http://127.0.0.1:7890/"
        );
        assert_eq!(
            https_proxy("http=127.0.0.1:8888;HTTPS=127.0.0.1:7890")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:7890/"
        );
        assert!(https_proxy("http=127.0.0.1:8888").is_none());
        assert!(https_proxy("").is_none());
    }
}

/// Open a URL in the default browser without flashing a `cmd` window.
pub fn open_url(url: &str) {
    if url.trim().is_empty() {
        return;
    }
    #[cfg(windows)]
    {
        // ShellExecuteW — no intermediate console.
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let wide: Vec<u16> = std::ffi::OsStr::new(url)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let op: Vec<u16> = OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            // HINSTANCE > 32 means success (historical Win16 convention).
            let rc = ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            );
            if (rc as isize) <= 32 {
                // Fallback: still hide the console.
                let _ = command("cmd")
                    .args(["/C", "start", "", url])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            }
        }
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}
