#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! `nro-client.exe`: Pure Rust NRO v250 30 FPS Interactive Relay Viewer (`MOD X Auto Săn Boss & Kẹp Khu Pro`).
//! Attaches/detaches to `nro-swarm.exe` in 1-3s with 0ms TeaMobi disconnect, 0 relog, 0 lost zone slot!

mod app;
mod hud;
mod relay_bridge;
mod rms_cache;
mod win32_ffi;
mod win32_host;

use std::env;

use app::{run_selftest, ClientApp, ClientCliOptions};
use win32_host::run_win32_window;

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(dw_process_id: u32) -> i32;
}

#[cfg(windows)]
fn attach_parent_console_if_cli(args: &[String]) {
    let want_console = args.iter().any(|a| {
        matches!(a.as_str(), "--help" | "-h" | "--selftest" | "--smoke-window-ms")
    });
    if want_console {
        unsafe {
            let _ = AttachConsole(0xFFFF_FFFF);
        }
    }
}

fn main() {
    cs_rt::install_silent_try_panic_hook();
    let args: Vec<String> = env::args().collect();
    #[cfg(windows)]
    attach_parent_console_if_cli(&args);

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("nro-client v1.0 (MOD X Auto San Boss - Pure Rust 30FPS Relay Viewer)");
        println!("  --stdin-launch          Read launch JSON from STDIN");
        println!("  --assets <dir>          Path to game\\assets");
        println!("  --width <px> --height <px>");
        println!("  --selftest              Run offline render self-test");
        println!("  --smoke-window-ms <ms>  Verify Win32 DIB window paint");
        return;
    }

    let opts = ClientCliOptions::parse(&args);
    if opts.selftest {
        match run_selftest(&opts) {
            Ok(msg) => println!("{}", msg),
            Err(err) => {
                eprintln!("NRO_CLIENT_SELFTEST: FAIL - {}", err);
                std::process::exit(1);
            }
        }
        if opts.smoke_window_ms.is_none() {
            return;
        }
    }

    let connect_io = opts.smoke_window_ms.is_none();
    let app = match ClientApp::new(&opts, connect_io) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("nro-client boot error: {}", err);
            std::process::exit(1);
        }
    };
    match run_win32_window(app, opts.smoke_window_ms) {
        Ok(painted) => {
            if let Some(ms) = opts.smoke_window_ms {
                if !painted {
                    eprintln!("NRO_CLIENT_SMOKE_WINDOW: FAIL (no DIB blit occurred)");
                    std::process::exit(1);
                }
                println!("NRO_CLIENT_SMOKE_WINDOW: PASS ({}ms)", ms);
            }
        }
        Err(err) => {
            eprintln!("nro-client error: {}", err);
            std::process::exit(1);
        }
    }
}
