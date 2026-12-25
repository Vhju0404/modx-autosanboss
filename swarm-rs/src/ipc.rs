use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::sleep;

use crate::bot::boss_fsm::BotFsm;
use crate::bot::profile::BossOutboundEvent;
use crate::state::SessionState;
use crate::world::shared::SharedWorld;

const BRAND_TITLE: &str = "MOD X";
const BRAND_TEAM: &str = "H TEAM";
const BRAND_KEY: &str = "HX9#2026!HTEAM@MODX";

pub fn compute_session_sig(account_id: &str) -> String {
    let s = format!("{}:{}:{}:C:{}", BRAND_TITLE, BRAND_TEAM, BRAND_KEY, account_id.trim());
    let mut h: u64 = 14695981039346656037u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211u64);
    }
    format!("{:016x}", h)
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerCmd {
    pub cmd: String,
    #[serde(default)]
    pub data: serde_json::Value,
}

#[derive(Serialize)]
struct HelloMsg<'a> {
    #[serde(rename = "type")]
    msg_type: &'static str,
    account_id: &'a str,
    username: &'a str,
    pid: u32,
    sig: String,
}

#[derive(Serialize)]
struct EventWrap<'a> {
    #[serde(rename = "type")]
    msg_type: &'static str,
    account_id: &'a str,
    username: &'a str,
    payload: EventBody<'a>,
}

#[derive(Serialize)]
struct EventBody<'a> {
    kind: &'a str,
    message: &'a str,
}

#[derive(Serialize)]
struct BossEventWrap<'a> {
    #[serde(rename = "type")]
    msg_type: &'static str,
    account_id: &'a str,
    username: &'a str,
    payload: BossOutboundEvent,
}

#[derive(Serialize)]
struct CaptchaWrap<'a> {
    #[serde(rename = "type")]
    msg_type: &'static str,
    account_id: &'a str,
    username: &'a str,
    payload: CaptchaBody<'a>,
}

#[derive(Serialize)]
struct CaptchaBody<'a> {
    request_id: &'a str,
    image_b64: String,
    hint: &'a str,
}

#[derive(Serialize)]
struct TelemetryWrap<'a> {
    #[serde(rename = "type")]
    msg_type: &'static str,
    account_id: &'a str,
    username: &'a str,
    payload: TelemetryBody,
}

#[derive(Serialize)]
struct TelemetryBody {
    char_name: String,
    gender: i8,
    map_id: i32,
    map_name: String,
    zone_id: i8,
    zone_players: usize,
    zone_max: i8,
    cx: i16,
    cy: i16,
    hp: i64,
    hp_max: i64,
    mp: i64,
    mp_max: i64,
    power: i64,
    xu: i64,
    luong: i32,
    luong_khoa: i32,
    task_id: i16,
    task_index: i8,
    bean_count: i32,
    state: String,
    status: String,
    deaths: u32,
    in_world: bool,
    tdlt_active: bool,
    role: String,
    headless: bool,
    paused: bool,
}

pub struct HubBridge {
    account_id: String,
    username: String,
    out_tx: mpsc::Sender<String>,
    cmd_rx: mpsc::Receiver<ServerCmd>,
}

impl HubBridge {
    pub fn spawn(hub_port: u16, account_id: String, username: String) -> Self {
        let (out_tx, mut out_rx) = mpsc::channel::<String>(256);
        let (cmd_tx, cmd_rx) = mpsc::channel::<ServerCmd>(128);
        let aid = account_id.clone();
        let uname = username.clone();

        tokio::spawn(async move {
            let addr = format!("127.0.0.1:{}", hub_port);
            loop {
                match TcpStream::connect(&addr).await {
                    Ok(stream) => {
                        let _ = stream.set_nodelay(true);
                        let (r, mut w) = stream.into_split();
                        let hello = HelloMsg {
                            msg_type: "hello",
                            account_id: &aid,
                            username: &uname,
                            pid: std::process::id(),
                            sig: compute_session_sig(&aid),
                        };
                        if let Ok(line) = serde_json::to_string(&hello) {
                            if w.write_all(format!("{}\n", line).as_bytes()).await.is_err() {
                                sleep(Duration::from_secs(2)).await;
                                continue;
                            }
                        }
                        let mut lines = BufReader::new(r).lines();
                        let mut rx_closed = false;
                        loop {
                            tokio::select! {
                                maybe_out = out_rx.recv() => {
                                    match maybe_out {
                                        Some(line) => {
                                            if w.write_all(line.as_bytes()).await.is_err() {
                                                break;
                                            }
                                        }
                                        None => {
                                            rx_closed = true;
                                            break;
                                        }
                                    }
                                }
                                res = lines.next_line() => {
                                    match res {
                                        Ok(Some(line)) => {
                                            let trimmed = line.trim();
                                            if !trimmed.is_empty() {
                                                if let Ok(cmd) = serde_json::from_str::<ServerCmd>(trimmed) {
                                                    let _ = cmd_tx.try_send(cmd);
                                                }
                                            }
                                        }
                                        _ => break,
                                    }
                                }
                            }
                        }
                        if rx_closed {
                            break;
                        }
                    }
                    Err(_) => {
                        if out_rx.is_closed() {
                            break;
                        }
                    }
                }
                sleep(Duration::from_secs(2)).await;
            }
        });

        Self {
            account_id,
            username,
            out_tx,
            cmd_rx,
        }
    }

    pub fn try_recv_cmd(&mut self) -> Option<ServerCmd> {
        self.cmd_rx.try_recv().ok()
    }

    pub fn send_event(&self, kind: &str, message: &str) {
        let wrap = EventWrap {
            msg_type: "event",
            account_id: &self.account_id,
            username: &self.username,
            payload: EventBody { kind, message },
        };
        if let Ok(line) = serde_json::to_string(&wrap) {
            let _ = self.out_tx.try_send(format!("{}\n", line));
        }
    }

    pub fn send_boss_event(&self, ev: BossOutboundEvent) {
        let wrap = BossEventWrap {
            msg_type: "boss_event",
            account_id: &self.account_id,
            username: &self.username,
            payload: ev,
        };
        if let Ok(line) = serde_json::to_string(&wrap) {
            let _ = self.out_tx.try_send(format!("{}\n", line));
        }
    }

    pub fn send_captcha(&self, request_id: &str, png_bytes: &[u8], hint: &str) {
        let wrap = CaptchaWrap {
            msg_type: "captcha",
            account_id: &self.account_id,
            username: &self.username,
            payload: CaptchaBody {
                request_id,
                image_b64: b64_encode(png_bytes),
                hint,
            },
        };
        if let Ok(line) = serde_json::to_string(&wrap) {
            let _ = self.out_tx.try_send(format!("{}\n", line));
        }
    }

    pub fn send_telemetry(&self, st: &SessionState, fsm: &BotFsm, world: &Arc<SharedWorld>, now_ms: i64) {
        let z_info = st.zones.iter().find(|z| z.zone_id == st.zone_id);
        let z_players = z_info
            .map(|z| z.num_players.max(0) as usize)
            .unwrap_or_else(|| st.count_other_players() + 1);
        let z_max = z_info.map(|z| z.max_players.max(15)).unwrap_or(15);
        let body = TelemetryBody {
            char_name: st.char_name.clone(),
            gender: st.gender,
            map_id: st.map_id as i32,
            map_name: if st.map_name.is_empty() {
                world.map_name(st.map_id)
            } else {
                st.map_name.clone()
            },
            zone_id: st.zone_id,
            zone_players: z_players,
            zone_max: z_max,
            cx: st.cx,
            cy: st.cy,
            hp: st.hp,
            hp_max: st.hp_max,
            mp: st.mp,
            mp_max: st.mp_max,
            power: st.power,
            xu: st.xu,
            luong: st.luong,
            luong_khoa: st.luong_khoa,
            task_id: st.task.task_id,
            task_index: st.task.index,
            bean_count: st.count_beans_in_bag(world),
            state: fsm.state_name.clone(),
            status: fsm.state_detail.clone(),
            deaths: st.deaths,
            in_world: st.in_world(),
            tdlt_active: st.has_item_time(4387, now_ms),
            role: fsm.profile.role.clone(),
            headless: true,
            paused: fsm.paused_by_viewer,
        };
        let wrap = TelemetryWrap {
            msg_type: "telemetry",
            account_id: &self.account_id,
            username: &self.username,
            payload: body,
        };
        if let Ok(line) = serde_json::to_string(&wrap) {
            let _ = self.out_tx.try_send(format!("{}\n", line));
        }
    }

    pub fn send_login_heartbeat(&self, status: &str) {
        self.send_event("login_heartbeat", status);
    }
}

fn b64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((data.len() + 2) / 3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}
