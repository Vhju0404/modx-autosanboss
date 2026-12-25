use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex as StdMutex};

use serde::{Deserialize, Serialize};
use tokio::io::{self, AsyncBufReadExt, BufReader};
use tokio::sync::{oneshot, Mutex};

use crate::accounts::AccountCred;
use crate::bot::profile::BossBotProfile;
use crate::proxy::ProxyConfig;
use crate::session::run_boss_session;
use crate::session_conn::{ServerEndpoint, SessionConfig};
use crate::world::graph::MapGraph;
use crate::world::shared::SharedWorld;

#[derive(Deserialize)]
#[serde(tag = "op")]
enum DaemonOp {
    #[serde(rename = "start")]
    Start {
        account_id: String,
        username: String,
        password: String,
        host: String,
        port: u16,
        #[serde(default)]
        proxy: String,
        #[serde(default)]
        hub_port: u16,
        #[serde(default)]
        server_id: String,
        #[serde(default)]
        profile: BossBotProfile,
    },
    #[serde(rename = "stop")]
    Stop { account_id: String },
    #[serde(rename = "shutdown")]
    Shutdown,
}

#[derive(Serialize)]
struct DaemonEvent<'a> {
    ev: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    account_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

/// Sync stdout writer guarded by `std::sync::Mutex` so broken pipe on parent QLTK exit
/// can NEVER trigger Tokio 1.38 `JoinHandle polled after completion` panic!
fn emit_stdout(out_mu: &Arc<StdMutex<std::io::Stdout>>, ev: &DaemonEvent<'_>) {
    if let Ok(line) = serde_json::to_string(ev) {
        if let Ok(mut w) = out_mu.lock() {
            if w.write_all(format!("{}\n", line).as_bytes()).is_ok() {
                let _ = w.flush();
            }
        }
    }
}

pub async fn run_daemon(world: Arc<SharedWorld>, graph: Arc<MapGraph>) {
    let stdout = Arc::new(StdMutex::new(std::io::stdout()));
    let active: Arc<Mutex<HashMap<String, (u64, oneshot::Sender<()>)>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut next_gen: u64 = 1;

    emit_stdout(
        &stdout,
        &DaemonEvent {
            ev: "ready",
            pid: Some(std::process::id()),
            account_id: None,
            reason: None,
        },
    );

    let mut lines = BufReader::new(io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let op = match serde_json::from_str::<DaemonOp>(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("bad daemon json: {}", e);
                emit_stdout(
                    &stdout,
                    &DaemonEvent {
                        ev: "error",
                        pid: None,
                        account_id: None,
                        reason: Some(&msg),
                    },
                );
                continue;
            }
        };
        match op {
            DaemonOp::Start {
                account_id,
                username,
                password,
                host,
                port,
                proxy,
                hub_port,
                server_id,
                profile,
            } => {
                if let Some((_, prev)) = active.lock().await.remove(&account_id) {
                    let _ = prev.send(());
                }
                let base_proxy = if proxy.trim().is_empty()
                    || proxy.trim().eq_ignore_ascii_case("home")
                    || proxy.trim().eq_ignore_ascii_case("direct")
                {
                    ProxyConfig::direct()
                } else {
                    match ProxyConfig::parse(&proxy) {
                        Ok(p) => p,
                        Err(e) => {
                            let reason = format!("proxy error: {}", e);
                            emit_stdout(
                                &stdout,
                                &DaemonEvent {
                                    ev: "stopped",
                                    pid: None,
                                    account_id: Some(&account_id),
                                    reason: Some(&reason),
                                },
                            );
                            continue;
                        }
                    }
                };
                let ep_id = if server_id.trim().is_empty() { host.clone() } else { server_id };
                let cfg = SessionConfig {
                    account_id: account_id.clone(),
                    cred: AccountCred { username, password },
                    server: ServerEndpoint { id: ep_id, host, port },
                    base_proxy,
                    hub_port,
                    profile,
                };
                let my_gen = next_gen;
                next_gen = next_gen.wrapping_add(1);
                let (stop_tx, stop_rx) = oneshot::channel();
                active.lock().await.insert(account_id.clone(), (my_gen, stop_tx));
                emit_stdout(
                    &stdout,
                    &DaemonEvent {
                        ev: "started",
                        pid: None,
                        account_id: Some(&account_id),
                        reason: None,
                    },
                );

                let w = world.clone();
                let g = graph.clone();
                let out_ref = stdout.clone();
                let act_ref = active.clone();
                let aid = account_id.clone();
                tokio::spawn(async move {
                    let outcome = run_boss_session(&cfg, w, g, Some(stop_rx)).await;
                    {
                        let mut guard = act_ref.lock().await;
                        if guard.get(&aid).map(|(gen, _)| *gen) == Some(my_gen) {
                            guard.remove(&aid);
                        }
                    }
                    let reason = format!("{:?}", outcome);
                    emit_stdout(
                        &out_ref,
                        &DaemonEvent {
                            ev: "stopped",
                            pid: None,
                            account_id: Some(&aid),
                            reason: Some(&reason),
                        },
                    );
                });
            }
            DaemonOp::Stop { account_id } => {
                if let Some((_, tx)) = active.lock().await.remove(&account_id) {
                    let _ = tx.send(());
                }
            }
            DaemonOp::Shutdown => break,
        }
    }

    let mut map = active.lock().await;
    for (_, (_, tx)) in map.drain() {
        let _ = tx.send(());
    }
}
