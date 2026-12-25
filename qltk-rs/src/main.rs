#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(non_snake_case)]

pub mod account_parser;
pub mod app;
pub mod captcha;
pub mod hub;
pub mod manager;
pub mod model;
pub mod notify;
pub mod proxy;
pub mod shard_pool;
pub mod store;
pub mod viewer_proc;
pub mod win32;
pub mod winhttp;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::app::http_server::start_http_server;
use crate::app::App;
use crate::store::layout::{tray_tooltip_text, APP_ICON_BYTES};
use crate::win32::tray::{request_tray_quit, run_tray_loop, TrayCallbacks};
use crate::win32::util::{acquire_single_instance, open_app_window, release_single_instance};

pub fn resolve_base_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("game").is_dir() || dir.join("data").is_dir() {
                return dir.to_path_buf();
            }
            if let Some(p1) = dir.parent() {
                if let Some(p2) = p1.parent() {
                    if p2.join("game").is_dir() || p2.join("data").is_dir() {
                        return p2.to_path_buf();
                    }
                }
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn read_saved_ui_port(base_dir: &Path) -> u16 {
    let p = base_dir.join("data").join("settings.json");
    if let Ok(bytes) = std::fs::read(p) {
        let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(trimmed) {
            if let Some(port) = v.get("ui_port").and_then(|x| x.as_u64()) {
                if (1024..=65535).contains(&port) {
                    return port as u16;
                }
            }
        }
    }
    20369
}

fn install_panic_hook(base_dir: &Path) {
    let log_dir = base_dir.join("logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let panic_path = log_dir.join("qltk_panic.log");
    std::panic::set_hook(Box::new(move |info| {
        let msg = format!("[{}] PANIC: {}\n", crate::model::now_unix_ms(), info);
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&panic_path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, msg.as_bytes()));
    }));
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(dw_process_id: u32) -> i32;
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    if args.iter().any(|a| a.eq_ignore_ascii_case("--smoke")) {
        unsafe {
            let _ = AttachConsole(0xFFFF_FFFF);
        }
    }
    let mut minimized = false;
    let mut custom_base_dir: Option<PathBuf> = None;
    let mut custom_port: Option<u16> = None;
    let mut smoke_only = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].trim().to_ascii_lowercase();
        if a == "--minimized" || a == "-minimized" || a == "--tray" {
            minimized = true;
        } else if a == "--smoke" {
            smoke_only = true;
        } else if a == "--base-dir" && i + 1 < args.len() {
            custom_base_dir = Some(PathBuf::from(&args[i + 1]));
            i += 1;
        } else if a == "--port" && i + 1 < args.len() {
            if let Ok(p) = args[i + 1].parse::<u16>() {
                custom_port = Some(p);
            }
            i += 1;
        }
        i += 1;
    }

    let base_dir = custom_base_dir.clone().unwrap_or_else(resolve_base_dir);
    install_panic_hook(&base_dir);
    let preferred_port = custom_port.unwrap_or_else(|| read_saved_ui_port(&base_dir));

    let h_mutex = if custom_base_dir.is_none() && !smoke_only {
        let (h, acquired) = acquire_single_instance(r"Local\ModXHTeamAutoSanBoss_Instance");
        if !acquired {
            if !minimized {
                open_app_window(&format!("http://127.0.0.1:{}", preferred_port));
            }
            return;
        }
        h
    } else {
        0
    };

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .thread_name("boss-qltk")
        .build()
    {
        Ok(r) => Arc::new(r),
        Err(e) => {
            eprintln!("Tokio runtime init failed: {}", e);
            release_single_instance(h_mutex);
            return;
        }
    };

    let app = match App::new(base_dir.clone()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("App init failed: {}", e);
            release_single_instance(h_mutex);
            return;
        }
    };

    if let Err(e) = rt.block_on(app.startup()) {
        eprintln!("App startup failed: {}", e);
        release_single_instance(h_mutex);
        return;
    }

    let icon_path = app.store.runtime_dir().join("app.ico");
    if !APP_ICON_BYTES.is_empty() {
        let _ = std::fs::write(&icon_path, APP_ICON_BYTES);
    }

    let ui_port = custom_port.unwrap_or_else(|| {
        let p = app.store.get_settings().ui_port;
        if (1024..=65535).contains(&p) { p as u16 } else { 20369 }
    });

    let actual_port = match rt.block_on(start_http_server(app.clone(), ui_port)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{}", e);
            rt.block_on(app.shutdown());
            release_single_instance(h_mutex);
            return;
        }
    };

    if smoke_only {
        let boot = app.get_bootstrap();
        println!(
            "SMOKE_OK port={} hub={} accounts={} presets={} servers={}",
            actual_port,
            boot.hub_port,
            boot.rows.len(),
            boot.presets.len(),
            boot.servers.len()
        );
        rt.block_on(app.shutdown());
        release_single_instance(h_mutex);
        return;
    }

    let ui_url = format!("http://127.0.0.1:{}", actual_port);

    rt.spawn(async {
        if tokio::signal::ctrl_c().await.is_ok() {
            request_tray_quit();
        }
    });

    if !minimized {
        let url_open = ui_url.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(220));
            open_app_window(&url_open);
        });
    }

    let url_tray = ui_url.clone();
    let app_stop = app.clone();
    let rt_stop = rt.clone();
    let app_quit = app.clone();
    let rt_quit = rt.clone();

    run_tray_loop(TrayCallbacks {
        tooltip: tray_tooltip_text(actual_port as i32),
        open_ui_label: "Mở Web QLTK Săn Boss & Kẹp Khu".to_string(),
        icon_path: icon_path.to_string_lossy().to_string(),
        on_open_ui: Arc::new(move || open_app_window(&url_tray)),
        on_open_web_ui: None,
        on_stop_all: Arc::new(move || {
            let a = app_stop.clone();
            rt_stop.spawn(async move {
                a.mgr.stop_all().await;
            });
        }),
        on_quit: Arc::new(move || {
            rt_quit.block_on(app_quit.shutdown());
        }),
    });

    release_single_instance(h_mutex);
}
