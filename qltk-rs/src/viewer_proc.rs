//! Manages Pure Rust NRO v250 `--relay` viewer windows (`game\nro-client.exe`)
//! for 0ms two-way `Hiện ⇄ Ẩn` without dropping the TeaMobi TCP connection or zone slot!

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::model::{Account, ServerConfig};
use crate::win32::util;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone)]
pub struct ClientLaunchSpec {
    pub account: Account,
    pub server: ServerConfig,
    pub hub_port: u16,
    pub relay_port: u16,
    pub window_title: String,
    pub privacy_mode: bool,
    pub eco_mode: String,
}

#[derive(Clone)]
pub struct ViewerWindowInfo {
    pub pid: u32,
    pub hwnd: usize,
    pub stt: usize,
}

pub fn parse_window_stt(title: &str) -> usize {
    let digits: String = title.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().unwrap_or(usize::MAX)
}

pub struct ViewerManager {
    base_dir: PathBuf,
    inner: Arc<Mutex<HashMap<String, ViewerWindowInfo>>>,
}

impl ViewerManager {
    pub fn new(base_dir: PathBuf) -> Self {
        Self {
            base_dir,
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn resolve_client_exe(&self) -> (PathBuf, PathBuf) {
        let mut game_dir = self.base_dir.join("game");
        if !game_dir.join("nro-client.exe").is_file() {
            if let Ok(cur) = std::env::current_exe() {
                if let Some(p) = cur.parent() {
                    let alt = p.join("game");
                    if alt.join("nro-client.exe").is_file() {
                        game_dir = alt;
                    }
                }
            }
        }
        (game_dir.join("nro-client.exe"), game_dir.join("assets"))
    }

    pub fn is_open(&self, account_id: &str) -> bool {
        let mut g = self.inner.lock().unwrap();
        if let Some(w) = g.get(account_id) {
            if util::is_process_alive(w.pid) {
                return true;
            }
            g.remove(account_id);
        }
        false
    }

    pub fn get_pid(&self, account_id: &str) -> u32 {
        let mut g = self.inner.lock().unwrap();
        if let Some(w) = g.get(account_id) {
            if util::is_process_alive(w.pid) {
                return w.pid;
            }
            g.remove(account_id);
        }
        0
    }

    pub fn open_count(&self) -> usize {
        let mut g = self.inner.lock().unwrap();
        g.retain(|_, w| util::is_process_alive(w.pid));
        g.len()
    }

    pub fn open_relay_viewer(&self, spec: ClientLaunchSpec) -> Result<u32, String> {
        let (exe, assets) = self.resolve_client_exe();
        if !exe.is_file() {
            return Err(format!("thiếu {}", exe.display()));
        }
        self.close_viewer(&spec.account.id);

        let stt = parse_window_stt(&spec.window_title);
        let payload = serde_json::json!({
            "account_id": spec.account.id,
            "username": spec.account.username,
            "password": "",
            "server_id": spec.server.id,
            "host": spec.server.host,
            "port": spec.server.port,
            "hub_port": spec.hub_port,
            "relay_port": spec.relay_port,
            "window_title": spec.window_title,
            "privacy_mode": spec.privacy_mode,
            "eco_mode": spec.eco_mode,
            "assets_dir": assets.to_string_lossy(),
        });

        let mut cmd = Command::new(&exe);
        cmd.arg("--stdin-launch")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|e| format!("spawn nro-client: {}", e))?;
        let pid = child.id();
        if let Some(mut stdin) = child.stdin.take() {
            let line = format!("{}\n", payload);
            let _ = stdin.write_all(line.as_bytes());
            let _ = stdin.flush();
        }

        self.inner.lock().unwrap().insert(
            spec.account.id.clone(),
            ViewerWindowInfo { pid, hwnd: 0, stt },
        );

        let inner_ref = self.inner.clone();
        let aid = spec.account.id.clone();
        std::thread::spawn(move || {
            for _ in 0..30 {
                let h = util::find_any_main_window_by_pid(pid);
                if h != 0 {
                    if let Ok(mut g) = inner_ref.lock() {
                        if let Some(w) = g.get_mut(&aid) {
                            if w.pid == pid {
                                w.hwnd = h;
                            }
                        }
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Ok(pid)
    }

    pub fn close_viewer(&self, account_id: &str) {
        let pid = {
            self.inner.lock().unwrap().remove(account_id).map(|w| w.pid)
        };
        if let Some(pid) = pid {
            if util::is_process_alive(pid) {
                util::kill_process(pid);
            }
        }
    }

    pub fn close_all(&self) {
        let pids: Vec<u32> = {
            self.inner.lock().unwrap().drain().map(|(_, w)| w.pid).collect()
        };
        for pid in pids {
            if util::is_process_alive(pid) {
                util::kill_process(pid);
            }
        }
    }

    pub fn focus_viewer(&self, account_id: &str) -> bool {
        let hwnd = {
            let mut g = self.inner.lock().unwrap();
            let Some(w) = g.get_mut(account_id) else { return false };
            if !util::is_process_alive(w.pid) {
                g.remove(account_id);
                return false;
            }
            if w.hwnd == 0 {
                let h = util::find_any_main_window_by_pid(w.pid);
                if h != 0 {
                    w.hwnd = h;
                }
            }
            w.hwnd
        };
        if hwnd != 0 {
            util::focus_window(hwnd);
            true
        } else {
            false
        }
    }

    pub fn arrange_all_sorted(&self) {
        let mut hwnds_sorted: Vec<(usize, usize)> = Vec::new();
        {
            let mut g = self.inner.lock().unwrap();
            g.retain(|_, w| util::is_process_alive(w.pid));
            for w in g.values_mut() {
                if w.hwnd == 0 {
                    let h = util::find_any_main_window_by_pid(w.pid);
                    if h != 0 {
                        w.hwnd = h;
                    }
                }
                if w.hwnd != 0 {
                    hwnds_sorted.push((w.stt, w.hwnd));
                }
            }
        }
        hwnds_sorted.sort_by_key(|&(stt, h)| (stt, h));
        let ordered: Vec<usize> = hwnds_sorted.into_iter().map(|(_, h)| h).collect();
        if !ordered.is_empty() {
            util::arrange_grid_with_options(&ordered, 540, 360, false);
        }
    }
}
