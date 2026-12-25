//! Sharded `nro-swarm.exe` daemon process pool (max 40 accounts per shard process).

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, watch};

use nro_swarm::bot::profile::BossBotProfile;
use crate::model::{Account, ServerConfig};
use crate::proxy::format_proxy_uri;
use crate::win32::util;

pub const MAX_ACCS_PER_SHARD: usize = 40;
const MAX_SHARD_LOG_BYTES: u64 = 2 * 1024 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone)]
pub struct SwarmLaunchSpec {
    pub account: Account,
    pub server: ServerConfig,
    pub profile: BossBotProfile,
    pub proxy_str: String,
    pub proxy_type: String,
    pub hub_port: u16,
}

#[derive(Deserialize)]
struct DaemonEventMsg {
    #[serde(default)]
    ev: String,
    #[serde(default)]
    account_id: String,
    #[serde(default)]
    reason: String,
}

struct ShardEntry {
    shard_id: usize,
    pid: u32,
    stdin_tx: mpsc::Sender<String>,
    active: HashSet<String>,
    ready_rx: watch::Receiver<bool>,
}

struct PoolInner {
    shards: HashMap<usize, ShardEntry>,
    acc_to_shard: HashMap<String, usize>,
    next_shard_id: usize,
}

pub type OnSwarmExitCb = Arc<dyn Fn(String, String) + Send + Sync>;

pub struct ShardPool {
    base_dir: PathBuf,
    logs_dir: PathBuf,
    on_exit: OnSwarmExitCb,
    inner: Arc<Mutex<PoolInner>>,
}

impl ShardPool {
    pub fn new(base_dir: PathBuf, on_exit: OnSwarmExitCb) -> Self {
        let logs_dir = base_dir.join("logs");
        let _ = fs::create_dir_all(&logs_dir);
        Self {
            base_dir,
            logs_dir,
            on_exit,
            inner: Arc::new(Mutex::new(PoolInner {
                shards: HashMap::new(),
                acc_to_shard: HashMap::new(),
                next_shard_id: 1,
            })),
        }
    }

    pub fn resolve_swarm_exe(&self) -> (PathBuf, PathBuf) {
        let mut game_dir = self.base_dir.join("game");
        if !game_dir.join("nro-swarm.exe").is_file() {
            if let Ok(cur) = std::env::current_exe() {
                if let Some(p) = cur.parent() {
                    let alt = p.join("game");
                    if alt.join("nro-swarm.exe").is_file() {
                        game_dir = alt;
                    }
                }
            }
        }
        (
            game_dir.join("nro-swarm.exe"),
            game_dir.join("assets").join("files"),
        )
    }

    pub fn is_account_active(&self, account_id: &str) -> bool {
        let g = self.inner.lock().unwrap();
        if let Some(&sid) = g.acc_to_shard.get(account_id) {
            if let Some(sh) = g.shards.get(&sid) {
                return sh.active.contains(account_id) && util::is_process_alive(sh.pid);
            }
        }
        false
    }

    pub fn shard_pids_with_counts(&self) -> Vec<(u32, usize)> {
        self.inner
            .lock()
            .unwrap()
            .shards
            .values()
            .filter(|s| util::is_process_alive(s.pid) && !s.active.is_empty())
            .map(|s| (s.pid, s.active.len()))
            .collect()
    }

    pub fn get_pid(&self, account_id: &str) -> u32 {
        let g = self.inner.lock().unwrap();
        if let Some(&sid) = g.acc_to_shard.get(account_id) {
            if let Some(sh) = g.shards.get(&sid) {
                if util::is_process_alive(sh.pid) {
                    return sh.pid;
                }
            }
        }
        0
    }

    pub async fn start_account(&self, spec: SwarmLaunchSpec) -> Result<u32, String> {
        let (exe, assets) = self.resolve_swarm_exe();
        if !exe.is_file() {
            return Err(format!("thiếu {}", exe.display()));
        }
        self.stop_account(&spec.account.id).await;

        let (shard_id, pid, tx, mut ready_rx) = self.pick_or_spawn_shard(&exe, &assets)?;

        if !*ready_rx.borrow() {
            let _ = tokio::time::timeout(Duration::from_secs(6), ready_rx.changed()).await;
        }

        let proxy_uri = format_proxy_uri(&spec.proxy_str, &spec.proxy_type);
        let cmd = serde_json::json!({
            "op": "start",
            "account_id": spec.account.id,
            "username": spec.account.username,
            "password": spec.account.password,
            "host": spec.server.host,
            "port": spec.server.port,
            "proxy": proxy_uri,
            "hub_port": spec.hub_port,
            "server_id": spec.server.id,
            "profile": spec.profile,
        });
        let line = format!("{}\n", cmd);
        {
            let mut g = self.inner.lock().unwrap();
            if let Some(sh) = g.shards.get_mut(&shard_id) {
                sh.active.insert(spec.account.id.clone());
                g.acc_to_shard.insert(spec.account.id.clone(), shard_id);
            }
        }
        if tx.send(line).await.is_err() {
            let mut g = self.inner.lock().unwrap();
            if let Some(sh) = g.shards.get_mut(&shard_id) {
                sh.active.remove(&spec.account.id);
            }
            g.acc_to_shard.remove(&spec.account.id);
            return Err("không gửi được lệnh khởi chạy sang nro-swarm".into());
        }
        Ok(pid)
    }

    pub async fn stop_account(&self, account_id: &str) {
        let tx = {
            let mut g = self.inner.lock().unwrap();
            if let Some(sid) = g.acc_to_shard.remove(account_id) {
                if let Some(sh) = g.shards.get_mut(&sid) {
                    sh.active.remove(account_id);
                    Some(sh.stdin_tx.clone())
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(tx) = tx {
            let msg = format!("{}\n", serde_json::json!({"op": "stop", "account_id": account_id}));
            let _ = tx.send(msg).await;
        }
    }

    pub async fn shutdown_all(&self) {
        let entries: Vec<(u32, mpsc::Sender<String>)> = {
            let mut g = self.inner.lock().unwrap();
            g.acc_to_shard.clear();
            g.shards.drain().map(|(_, s)| (s.pid, s.stdin_tx)).collect()
        };
        for (_, tx) in &entries {
            let _ = tx.send("{\"op\":\"shutdown\"}\n".to_string()).await;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        for (pid, _) in entries {
            if util::is_process_alive(pid) {
                util::kill_process(pid);
            }
        }
    }

    fn pick_or_spawn_shard(
        &self,
        exe: &PathBuf,
        assets: &PathBuf,
    ) -> Result<(usize, u32, mpsc::Sender<String>, watch::Receiver<bool>), String> {
        {
            let mut g = self.inner.lock().unwrap();
            let dead: Vec<usize> = g
                .shards
                .iter()
                .filter(|(_, s)| !util::is_process_alive(s.pid))
                .map(|(&k, _)| k)
                .collect();
            for sid in dead {
                if let Some(sh) = g.shards.remove(&sid) {
                    for aid in sh.active {
                        g.acc_to_shard.remove(&aid);
                    }
                }
            }
            if let Some(sh) = g
                .shards
                .values()
                .filter(|s| s.active.len() < MAX_ACCS_PER_SHARD)
                .min_by_key(|s| s.active.len())
            {
                return Ok((sh.shard_id, sh.pid, sh.stdin_tx.clone(), sh.ready_rx.clone()));
            }
        }

        let shard_id = {
            let mut g = self.inner.lock().unwrap();
            let id = g.next_shard_id;
            g.next_shard_id += 1;
            id
        };

        let log_path = self.logs_dir.join(format!("swarm_shard_{}.log", shard_id));
        if let Ok(md) = fs::metadata(&log_path) {
            if md.len() > MAX_SHARD_LOG_BYTES {
                let _ = fs::write(&log_path, b"");
            }
        }
        let stderr_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null());

        let mut cmd = Command::new(exe);
        cmd.arg("--assets")
            .arg(assets)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr_file);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|e| format!("spawn nro-swarm: {}", e))?;
        let pid = child.id().unwrap_or(0);
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;

        let (stdin_tx, mut stdin_rx) = mpsc::channel::<String>(256);
        let (ready_tx, ready_rx) = watch::channel(false);

        tokio::spawn(async move {
            let mut w: ChildStdin = stdin;
            while let Some(line) = stdin_rx.recv().await {
                if w.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                let _ = w.flush().await;
            }
        });

        let inner_ref = self.inner.clone();
        let on_exit = self.on_exit.clone();
        let log_ref = log_path.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(ev) = serde_json::from_str::<DaemonEventMsg>(line.trim()) else {
                    continue;
                };
                match ev.ev.as_str() {
                    "ready" => {
                        let _ = ready_tx.send(true);
                    }
                    "stopped" => {
                        if !ev.account_id.is_empty() {
                            {
                                let mut g = inner_ref.lock().unwrap();
                                if let Some(sh) = g.shards.get_mut(&shard_id) {
                                    sh.active.remove(&ev.account_id);
                                }
                                if g.acc_to_shard.get(&ev.account_id) == Some(&shard_id) {
                                    g.acc_to_shard.remove(&ev.account_id);
                                }
                            }
                            (on_exit)(ev.account_id, ev.reason);
                        }
                    }
                    _ => {}
                }
            }
            let status = child.wait().await.ok().and_then(|s| s.code());
            let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_ref) {
                let _ = writeln!(f, "[{}] shard #{} exited code={:?}", ts, shard_id, status);
            }
            let stranded: Vec<String> = {
                let mut g = inner_ref.lock().unwrap();
                if let Some(sh) = g.shards.remove(&shard_id) {
                    let v: Vec<String> = sh.active.into_iter().collect();
                    for aid in &v {
                        if g.acc_to_shard.get(aid) == Some(&shard_id) {
                            g.acc_to_shard.remove(aid);
                        }
                    }
                    v
                } else {
                    Vec::new()
                }
            };
            for aid in stranded {
                (on_exit)(aid, format!("shard exited ({:?})", status));
            }
        });

        {
            let mut g = self.inner.lock().unwrap();
            g.shards.insert(
                shard_id,
                ShardEntry {
                    shard_id,
                    pid,
                    stdin_tx: stdin_tx.clone(),
                    active: HashSet::new(),
                    ready_rx: ready_rx.clone(),
                },
            );
        }
        Ok((shard_id, pid, stdin_tx, ready_rx))
    }
}
