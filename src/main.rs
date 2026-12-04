#![cfg_attr(windows, windows_subsystem = "windows")]

use eframe::egui;
use grok_app::{AppConfig, GrokApp};
use std::io::Write;
use std::panic;
use std::path::PathBuf;

fn crash_log_path() -> PathBuf {
    AppConfig::config_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("crash.log")
}

/// Drop noisy arboard "image-only clipboard" paste errors from egui-winit.
fn install_quiet_log_filter() -> Result<(), log::SetLoggerError> {
    struct QuietArboard;
    impl log::Log for QuietArboard {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            metadata.level() <= log::Level::Warn
        }
        fn log(&self, record: &log::Record) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let msg = record.args().to_string();
            if msg.contains("arboard paste error")
                || msg.contains("clipboard contents were not available")
            {
                return;
            }
            // Keep real warnings/errors visible on stderr
            if record.level() <= log::Level::Warn {
                eprintln!("[{}] {}", record.level(), msg);
            }
        }
        fn flush(&self) {}
    }
    log::set_logger(&QuietArboard).map(|()| log::set_max_level(log::LevelFilter::Warn))
}

fn append_crash_log(msg: &str) {
    let path = crash_log_path();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(
            f,
            "[{}] {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            msg
        );
    }
    eprintln!("[GrokApp] {msg}");
}

#[cfg(windows)]
fn repair_startup_viewport(mut viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
    let min_size = egui::Vec2::from(grok_app::win_chrome::MIN_WINDOW_SIZE);
    // eframe applies saved geometry after the defaults, with its own 64 pt minimum.
    if viewport.inner_size.is_some_and(|size| {
        !size.is_finite() || size.x < min_size.x || size.y < min_size.y
    }) {
        append_crash_log("startup: discarded undersized saved window geometry");
        viewport.inner_size = Some(min_size);
        viewport.position = None;
    } else if viewport.position.is_some_and(|position| !position.is_finite()) {
        viewport.position = None;
    }
    viewport
}

#[cfg(windows)]
fn show_startup_error(error: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    let title: Vec<_> = "Grok GUI".encode_utf16().chain([0]).collect();
    let message: Vec<_> = format!(
        "Grok GUI 启动失败 / Grok GUI could not start.\n\n{error}\n\n日志 / Log: {}",
        crash_log_path().display()
    )
    .encode_utf16()
    .chain([0])
    .collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
}

fn main() {
    panic::set_hook(Box::new(|info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".into());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "Box<Any>".into()
        };
        append_crash_log(&format!("PANIC at {loc}: {payload}"));
    }));

    // Log to file even if console is closed
    let log_path = crash_log_path();
    let _ = std::fs::create_dir_all(log_path.parent().unwrap_or(std::path::Path::new(".")));

    // try_init: never panic if a global subscriber/logger is already installed
    // (second launch / hot reload edge cases).
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .try_init();

    // egui-winit calls arboard.get_text() on every Ctrl+V and log::error!s when
    // the clipboard is image-only. We handle image paste ourselves; silence that noise.
    let _ = install_quiet_log_filter();

    append_crash_log("startup: begin");

    let config = AppConfig::load();
    append_crash_log(&format!(
        "startup: config ok cwd={} model={} size={}x{}",
        config.cwd, config.model, config.window_width, config.window_height
    ));

    // Prefer OpenGL (glow) — wgpu crashes on some Windows GPU/driver combos
    // and looks exactly like a "flash exit".
    // Default size is large enough that sidebar + chat + composer fit on
    // typical 1080p / 125% DPI desktops without clipping the input bar.
    // Enforce a floor so older configs with a short height still show the composer.
    let min_size = grok_app::win_chrome::MIN_WINDOW_SIZE;
    let win_w = config.window_width.clamp(min_size[0], 2400.0);
    let win_h = config.window_height.clamp(min_size[1], 1600.0);

    // App icon from official Grok mark (reference/grok-app icons).
    let app_icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).ok();

    let window_title = "Grok GUI";

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([win_w, win_h])
        .with_min_inner_size(min_size)
        // Keep the eframe storage path used before the product rename.
        .with_app_id("Grok Desktop")
        .with_title(window_title)
        .with_active(true)
        .with_visible(true)
        .with_decorations(false)
        .with_transparent(false)
        .with_maximized(false);
    if let Some(icon) = app_icon {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        #[cfg(windows)]
        window_builder: Some(Box::new(repair_startup_viewport)),
        // A tray menu runs its own Win32 message loop. Save and shut down
        // before exiting rather than waiting for that loop to unwind.
        #[cfg(windows)]
        run_and_return: false,
        persist_window: true,
        centered: false,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    append_crash_log("startup: calling run_native (renderer=Glow)");

    let result = eframe::run_native(
        "Grok GUI",
        options,
        Box::new(|cc| {
            append_crash_log("startup: CreationContext");
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let app =
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| GrokApp::new(cc))) {
                    Ok(app) => app,
                    Err(e) => {
                        append_crash_log(&format!("GrokApp::new panicked: {e:?}"));
                        return Err(format!("init panic: {e:?}").into());
                    }
                };
            append_crash_log("startup: GrokApp ready — window should be visible");
            Ok(Box::new(app) as Box<dyn eframe::App>)
        }),
    );

    match result {
        Ok(()) => append_crash_log("shutdown: clean exit"),
        Err(e) => {
            append_crash_log(&format!("run_native FAILED: {e}"));
            #[cfg(windows)]
            show_startup_error(&e.to_string());
            std::process::exit(1);
        }
    }
}
