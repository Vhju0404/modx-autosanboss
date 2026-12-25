//! Account lifecycle operations: Start Visible / Start Headless / 0ms Two-Way Mode Switch / Stop / Sticky Proxy Bucketing.

use std::sync::Arc;
use std::time::Duration;

use crate::manager::Manager;
use crate::model::{now_unix_ms, Account, AppSettings, RuntimeStatus};
use crate::shard_pool::SwarmLaunchSpec;
use crate::viewer_proc::ClientLaunchSpec;

impl Manager {
    pub fn resolve_proxy_for_account(&self, acc: &Account, acc_index: usize, cfg: &AppSettings) -> (String, String, String) {
        match cfg.proxy_mode.as_str() {
            "rotating" => {
                let raw = cfg.rotating_proxy_raw.trim();
                if raw.is_empty() {
                    return (String::new(), String::new(), "Mạng nhà".into());
                }
                let per_ip = cfg.rotating_acc_per_ip.max(1) as usize;
                let bucket = acc_index / per_ip;
                let sid = {
                    let mut g = self.sticky_buckets.lock().unwrap();
                    g.entry(bucket)
                        .or_insert_with(nro_swarm::proxy::random_session_id)
                        .clone()
                };
                let templated = apply_sticky_session(raw, &sid);
                let lbl = format!("Xoay #{} ({} acc/IP)", bucket + 1, per_ip);
                (templated, cfg.rotating_proxy_type.clone(), lbl)
            }
            "static" => {
                let proxies = self.store.get_proxies();
                if proxies.is_empty() {
                    return (String::new(), String::new(), "Mạng nhà".into());
                }
                let chosen = if !acc.proxy_id.is_empty() {
                    proxies.iter().find(|p| p.id == acc.proxy_id)
                } else {
                    None
                }
                .unwrap_or_else(|| {
                    let per_ip = cfg.static_max_acc_per_ip.max(1) as usize;
                    let idx = (acc_index / per_ip) % proxies.len();
                    &proxies[idx]
                });
                let raw = if !chosen.raw.trim().is_empty() {
                    chosen.raw.clone()
                } else if !chosen.username.is_empty() {
                    format!("{}:{}:{}:{}", chosen.host, chosen.port, chosen.username, chosen.password)
                } else {
                    format!("{}:{}", chosen.host, chosen.port)
                };
                let lbl = format!("{}:{}", chosen.host, chosen.port);
                (raw, chosen.r#type.clone(), lbl)
            }
            _ => (String::new(), String::new(), "Mạng nhà".into()),
        }
    }

    pub fn build_window_title(&self, account_id: &str) -> String {
        let accs = self.store.get_accounts();
        let cfg = self.store.get_settings();
        let (stt, acc) = accs
            .iter()
            .enumerate()
            .find(|(_, a)| a.id == account_id)
            .map(|(i, a)| (i + 1, a))
            .unwrap_or((1, &accs[0]));
        let display = if cfg.privacy_mode {
            format!("Acc#{}", stt)
        } else {
            acc.username.clone()
        };
        format!("{} | MODX BOSS | {} [{}]", stt, display, acc.server_id.to_uppercase())
    }

    /// Synchronous 0ms mode switch for an already-active swarm account (avoids async recursion!).
    pub fn switch_active_swarm_mode(&self, account_id: &str, visible: bool) -> bool {
        let active = self
            .shards
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.is_account_active(account_id))
            .unwrap_or(false);
        if !active {
            return false;
        }
        if visible {
            self.relay.set_want(account_id, true);
            if self.viewers.is_open(account_id) {
                self.viewers.focus_viewer(account_id);
                return true;
            }
            if let Some(port) = self.relay.get_relay_port(account_id) {
                self.spawn_relay_viewer_now(account_id, port);
            } else {
                self.send_hub_cmd(account_id, "open_live_relay", serde_json::json!({}));
            }
        } else {
            self.relay.set_want(account_id, false);
            self.relay.set_relay_port(account_id, 0);
            self.viewers.close_viewer(account_id);
            self.viewers.arrange_all_sorted();
        }
        if let Some(rt) = self.runtimes.lock().unwrap().get_mut(account_id) {
            rt.headless = !visible;
        }
        self.emit_sse_pulse();
        true
    }

    pub fn spawn_relay_viewer_now(&self, account_id: &str, relay_port: u16) {
        let Some(acc) = self.store.get_account(account_id) else { return };
        let Some(srv) = self.store.get_server(&acc.server_id) else { return };
        let cfg = self.store.get_settings();
        let spec = ClientLaunchSpec {
            account: acc,
            server: srv,
            hub_port: self.hub_port(),
            relay_port,
            window_title: self.build_window_title(account_id),
            privacy_mode: cfg.privacy_mode,
            eco_mode: cfg.eco_mode,
        };
        match self.viewers.open_relay_viewer(spec) {
            Ok(_) => {
                if let Some(rt) = self.runtimes.lock().unwrap().get_mut(account_id) {
                    rt.headless = false;
                }
                self.viewers.arrange_all_sorted();
                self.emit_sse_pulse();
            }
            Err(e) => {
                self.add_log("ERR", account_id, &format!("Lỗi mở cửa sổ 0ms: {}", e));
            }
        }
    }

    pub async fn start_accounts(self: &Arc<Self>, ids: &[String], visible: bool) {
        let cfg = self.store.get_settings();
        let all = self.store.get_accounts();
        let delay = Duration::from_millis(cfg.launch_delay_ms.clamp(300, 10_000) as u64);

        for (i, id) in ids.iter().enumerate() {
            if self.switch_active_swarm_mode(id, visible) {
                continue;
            }
            let Some((acc_idx, acc)) = all.iter().enumerate().find(|(_, a)| &a.id == id) else {
                continue;
            };
            let Some(srv) = self.store.get_server(&acc.server_id) else {
                self.add_log("ERR", &acc.username, &format!("Không thấy server {}", acc.server_id));
                continue;
            };

            let my_gen = {
                let mut g = self.session_gen.lock().unwrap();
                let next = g.get(id).copied().unwrap_or(0).wrapping_add(1);
                g.insert(id.clone(), next);
                next
            };
            self.desired_run.lock().unwrap().insert(id.clone(), true);
            self.relay.set_want(id, visible);
            self.last_directives.lock().unwrap().remove(id);

            let (proxy_str, proxy_type, proxy_label) = self.resolve_proxy_for_account(acc, acc_idx, &cfg);
            {
                let mut rts = self.runtimes.lock().unwrap();
                rts.insert(
                    id.clone(),
                    RuntimeStatus {
                        account_id: id.clone(),
                        status: "starting".into(),
                        connected: false,
                        headless: !visible,
                        proxy_label: proxy_label.clone(),
                        state: "Starting".into(),
                        detail: "Đang khởi chạy phiên Rust...".into(),
                        battle_role: "Đang mở".into(),
                        started_at_ms: now_unix_ms(),
                        last_update_ms: now_unix_ms(),
                        ..Default::default()
                    },
                );
            }
            self.emit_sse_pulse();

            let spec = SwarmLaunchSpec {
                account: acc.clone(),
                server: srv,
                profile: self.build_bot_profile(acc, &cfg),
                proxy_str,
                proxy_type,
                hub_port: self.hub_port(),
            };
            let sp = self.shards.lock().unwrap().clone();
            if let Some(sp) = sp {
                // Re-check generation before spawning
                let still_wanted = self.desired_run.lock().unwrap().get(id).copied().unwrap_or(false)
                    && self.session_gen.lock().unwrap().get(id).copied() == Some(my_gen);
                if !still_wanted {
                    continue;
                }
                match sp.start_account(spec).await {
                    Ok(pid) => {
                        let still_ok = self.desired_run.lock().unwrap().get(id).copied().unwrap_or(false)
                            && self.session_gen.lock().unwrap().get(id).copied() == Some(my_gen);
                        if still_ok {
                            if let Some(rt) = self.runtimes.lock().unwrap().get_mut(id) {
                                rt.pid = pid;
                                rt.status = "running".into();
                            }
                        } else {
                            sp.stop_account(id).await;
                        }
                    }
                    Err(e) => {
                        if let Some(rt) = self.runtimes.lock().unwrap().get_mut(id) {
                            rt.status = "error".into();
                            rt.last_error = e.clone();
                            rt.detail = e.clone();
                        }
                        self.add_log("ERR", &acc.username, &format!("Lỗi mở acc: {}", e));
                    }
                }
            }
            self.emit_sse_pulse();
            if i + 1 < ids.len() {
                tokio::time::sleep(delay).await;
            }
        }
    }

    pub async fn switch_account_mode(self: &Arc<Self>, id: &str, visible: bool) {
        if self.switch_active_swarm_mode(id, visible) {
            return;
        }
        self.start_accounts(&[id.to_string()], visible).await;
    }

    pub async fn stop_accounts(self: &Arc<Self>, ids: &[String]) {
        let sp = self.shards.lock().unwrap().clone();
        for id in ids {
            self.desired_run.lock().unwrap().insert(id.clone(), false);
            {
                let mut g = self.session_gen.lock().unwrap();
                let next = g.get(id).copied().unwrap_or(0).wrapping_add(1);
                g.insert(id.clone(), next);
            }
            self.relay.clear_account(id);
            self.last_directives.lock().unwrap().remove(id);
            self.viewers.close_viewer(id);
            self.send_hub_cmd(id, "exit", serde_json::json!({}));
            if let Some(ref sp) = sp {
                sp.stop_account(id).await;
            }
            if let Some(rt) = self.runtimes.lock().unwrap().get_mut(id) {
                rt.status = "stopped".into();
                rt.connected = false;
                rt.in_world = false;
                rt.pid = 0;
                rt.ram_kb = 0;
                rt.battle_role = "—".into();
                rt.detail = "Đã dừng".into();
            }
        }
        self.viewers.arrange_all_sorted();
        self.reconcile_fleet();
        self.emit_sse_pulse();
    }

    pub async fn stop_all(self: &Arc<Self>) {
        let ids: Vec<String> = self.store.get_accounts().into_iter().map(|a| a.id).collect();
        self.stop_accounts(&ids).await;
        self.relay.clear_all();
        self.viewers.close_all();
        let sp = { self.shards.lock().unwrap().clone() };
        if let Some(sp) = sp {
            sp.shutdown_all().await;
        }
    }
}

fn apply_sticky_session(raw: &str, sid: &str) -> String {
    if raw.contains("{session}") {
        return raw.replace("{session}", sid);
    }
    if let Some(pos) = raw.find("-session-") {
        let after = &raw[pos + 9..];
        let end = after
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(after.len());
        return format!("{}-session-{}{}", &raw[..pos], sid, &after[end..]);
    }
    raw.to_string()
}
