// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // 1. Fast CLI IPC path BEFORE initializing GTK/WebView (`< 5 ms` on Linux/Unix).
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd) = parse_cli_control_flag(&args) {
        #[cfg(unix)]
        {
            match btype_lib::hotkeys::send_cli_socket_command(cmd) {
                Ok(()) => std::process::exit(0),
                Err(msg) => {
                    eprintln!("[btype] {msg}");
                    std::process::exit(1);
                }
            }
        }
        #[cfg(not(unix))]
        {
            // On Windows, `tauri-plugin-single-instance` forwards argv to the running instance.
            let _ = cmd;
        }
    }

    // 2. Linux WebKitGTK DMABuf & NVIDIA explicit-sync safeguard BEFORE WebView initialization.
    #[cfg(target_os = "linux")]
    {
        // GNOME Wayland does not allow absolute positioning of regular surfaces.
        // XWayland supports a bottom-anchored, click-through desktop overlay.
        if std::env::var_os("GDK_BACKEND").is_none()
            && std::env::var_os("DISPLAY").is_some()
            && btype_lib::injector::linux_wayland::is_gnome_wayland()
        {
            std::env::set_var("GDK_BACKEND", "x11");
        }
        configure_linux_webkit_renderer();
    }

    // 3. Launch Tauri v2 desktop runtime.
    btype_lib::run();
}

fn parse_cli_control_flag(args: &[String]) -> Option<&'static str> {
    for arg in args {
        match arg.as_str() {
            "--toggle" => return Some("toggle"),
            "--start" => return Some("start"),
            "--stop" => return Some("stop"),
            "--cancel" => return Some("cancel"),
            _ => {}
        }
    }
    None
}

/// Applies `WEBKIT_DISABLE_DMABUF_RENDERER=1` and `__NV_DISABLE_EXPLICIT_SYNC=1` ONLY when
/// proprietary NVIDIA (`/sys/module/nvidia`) or explicit Compatibility Mode requires it,
/// preserving smooth Mesa transparent compositing on Intel/AMD GPUs.
#[cfg(target_os = "linux")]
fn configure_linux_webkit_renderer() {
    let mode = std::env::var("BTYPE_DMABUF_MODE")
        .or_else(|_| std::env::var("VTOT_DMABUF_MODE"))
        .unwrap_or_else(|_| "auto".to_string())
        .to_ascii_lowercase();

    let nvidia_detected = std::path::Path::new("/sys/module/nvidia").exists();
    let compat_mode = btype_lib::config::read_renderer_compatibility_mode();

    let should_disable_dmabuf = match mode.as_str() {
        "force-off" => true,
        "force-on" => false,
        _ => compat_mode || nvidia_detected,
    };

    if should_disable_dmabuf {
        // Executed strictly single-threaded at process entry before spawning any worker threads.
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        if nvidia_detected {
            std::env::set_var("__NV_DISABLE_EXPLICIT_SYNC", "1");
        }
    }
}
