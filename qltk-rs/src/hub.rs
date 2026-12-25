//! Localhost NDJSON TCP Hub (`127.0.0.1:20368`) linking `ModX_HTeam_AutoSanBoss` and `nro-swarm.exe`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use nro_swarm::bot::profile::BossOutboundEvent;
use nro_swarm::ipc::compute_session_sig;

#[derive(Clone, Debug, Deserialize, Default)]
pub struct TelemetryPayload {
    #[serde(default)]
    pub char_name: String,
    #[serde(default)]
    pub gender: i8,
    #[serde(default)]
    pub map_id: i32,
    #[serde(default)]
    pub map_name: String,
    #[serde(default)]
    pub zone_id: i8,
    #[serde(default)]
    pub zone_players: usize,
    #[serde(default)]
    pub zone_max: i8,
    #[serde(default)]
    pub cx: i16,
    #[serde(default)]
    pub cy: i16,
    #[serde(default)]
    pub hp: i64,
    #[serde(default)]
    pub hp_max: i64,
    #[serde(default)]
    pub mp: i64,
    #[serde(default)]
    pub mp_max: i64,
    #[serde(default)]
    pub power: i64,
    #[serde(default)]
    pub xu: i64,
    #[serde(default)]
    pub luong: i32,
    #[serde(default)]
    pub luong_khoa: i32,
    #[serde(default)]
    pub task_id: i16,
    #[serde(default)]
    pub task_index: i8,
    #[serde(default)]
    pub bean_count: i32,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub deaths: u32,
    #[serde(default)]
    pub in_world: bool,
    #[serde(default)]
    pub tdlt_active: bool,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub headless: bool,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Deserialize)]
struct RawMsg {
    #[serde(rename = "type", default)]
    msg_type: String,
    #[serde(default)]
    account_id: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    sig: String,
    #[serde(default)]
    payload: Value,
}

#[derive(Serialize)]
struct OutCmd<'a> {
    cmd: &'a str,
    data: Value,
}

pub enum HubMessage {
    Hello { account_id: String, username: String, pid: u32 },
    Telemetry { account_id: String, payload: TelemetryPayload },
    Event { account_id: String, kind: String, message: String },
    BossEvent { account_id: String, event: BossOutboundEvent },
    Captcha { account_id: String, request_id: String, image_b64: String, hint: String },
    Disconnect { account_id: String },
}

pub type HubCallback = Arc<dyn Fn(HubMessage) + Send + Sync>;

struct PeerEntry {
    gen_id: u64,
    tx: mpsc::Sender<String>,
}

pub struct Hub {
    port: Mutex<u16>,
    peers: Mutex<HashMap<String, PeerEntry>>,
    next_gen: Mutex<u64>,
    cb: HubCallback,
}

impl Hub {
    pub fn new(cb: HubCallback) -> Arc<Self> {
        Arc::new(Self {
            port: Mutex::new(0),
            peers: Mutex::new(HashMap::new()),
            next_gen: Mutex::new(1),
            cb,
        })
    }

    pub fn port(&self) -> u16 {
        *self.port.lock().unwrap()
    }

    pub async fn start(self: &Arc<Self>, preferred_port: u16) -> Result<u16, String> {
        let mut listener = None;
        let mut actual = preferred_port;
        for p in preferred_port..=preferred_port.saturating_add(20) {
            if let Ok(ln) = TcpListener::bind(("127.0.0.1", p)).await {
                listener = Some(ln);
                actual = p;
                break;
            }
        }
        let ln = listener.ok_or_else(|| format!("không mở được Hub TCP quanh :{}", preferred_port))?;
        *self.port.lock().unwrap() = actual;

        let hub = self.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = ln.accept().await {
                let _ = stream.set_nodelay(true);
                let h = hub.clone();
                tokio::spawn(async move {
                    h.handle_conn(stream).await;
                });
            }
        });
        Ok(actual)
    }

    pub fn is_connected(&self, account_id: &str) -> bool {
        self.peers.lock().unwrap().contains_key(account_id)
    }

    pub fn send_to(&self, account_id: &str, cmd: &str, data: Value) -> bool {
        let tx = self.peers.lock().unwrap().get(account_id).map(|p| p.tx.clone());
        let Some(tx) = tx else { return false };
        if let Ok(line) = serde_json::to_string(&OutCmd { cmd, data }) {
            return tx.try_send(format!("{}\n", line)).is_ok();
        }
        false
    }

    async fn handle_conn(self: Arc<Self>, stream: TcpStream) {
        let (r, mut w) = stream.into_split();
        let (tx, mut rx) = mpsc::channel::<String>(256);

        let writer = tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if w.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
            }
        });

        let mut lines = BufReader::new(r).lines();
        let mut bound_id: Option<String> = None;
        let mut my_gen: u64 = 0;

        while let Ok(Some(line)) = lines.next_line().await {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<RawMsg>(trimmed) else {
                continue;
            };
            match msg.msg_type.as_str() {
                "hello" => {
                    let aid = msg.account_id.trim().to_string();
                    if aid.is_empty() || msg.sig != compute_session_sig(&aid) {
                        break;
                    }
                    let gen = {
                        let mut g = self.next_gen.lock().unwrap();
                        let cur = *g;
                        *g = cur.wrapping_add(1);
                        cur
                    };
                    self.peers.lock().unwrap().insert(aid.clone(), PeerEntry { gen_id: gen, tx: tx.clone() });
                    bound_id = Some(aid.clone());
                    my_gen = gen;
                    (self.cb)(HubMessage::Hello {
                        account_id: aid,
                        username: msg.username,
                        pid: msg.pid,
                    });
                }
                "telemetry" => {
                    if let Some(ref aid) = bound_id {
                        if let Ok(tel) = serde_json::from_value::<TelemetryPayload>(msg.payload) {
                            (self.cb)(HubMessage::Telemetry {
                                account_id: aid.clone(),
                                payload: tel,
                            });
                        }
                    }
                }
                "event" => {
                    if let Some(ref aid) = bound_id {
                        let kind = msg.payload.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let message = msg.payload.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        (self.cb)(HubMessage::Event {
                            account_id: aid.clone(),
                            kind,
                            message,
                        });
                    }
                }
                "boss_event" => {
                    if let Some(ref aid) = bound_id {
                        if let Ok(ev) = serde_json::from_value::<BossOutboundEvent>(msg.payload) {
                            (self.cb)(HubMessage::BossEvent {
                                account_id: aid.clone(),
                                event: ev,
                            });
                        }
                    }
                }
                "captcha" => {
                    if let Some(ref aid) = bound_id {
                        let request_id = msg.payload.get("request_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let image_b64 = msg.payload.get("image_b64").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let hint = msg.payload.get("hint").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        (self.cb)(HubMessage::Captcha {
                            account_id: aid.clone(),
                            request_id,
                            image_b64,
                            hint,
                        });
                    }
                }
                _ => {}
            }
        }

        if let Some(aid) = bound_id {
            let removed = {
                let mut g = self.peers.lock().unwrap();
                if g.get(&aid).map(|p| p.gen_id) == Some(my_gen) {
                    g.remove(&aid);
                    true
                } else {
                    false
                }
            };
            if removed {
                (self.cb)(HubMessage::Disconnect { account_id: aid });
            }
        }
        writer.abort();
    }
}
