//! Hub message & swarm-exit event routing into `BossCoordinator` + `RelayViewerState`.

use std::sync::Arc;

use nro_swarm::bot::profile::BossOutboundEvent;

use crate::hub::{HubMessage, TelemetryPayload};
use crate::manager::Manager;
use crate::model::now_unix_ms;

impl Manager {
    pub fn handle_hub_message(self: &Arc<Self>, msg: HubMessage) {
        match msg {
            HubMessage::Hello { account_id, pid, .. } => self.on_hub_hello(&account_id, pid),
            HubMessage::Telemetry { account_id, payload } => self.on_hub_telemetry(&account_id, payload),
            HubMessage::Event { account_id, kind, message } => self.on_hub_event(&account_id, &kind, &message),
            HubMessage::BossEvent { account_id, event } => self.on_hub_boss_event(&account_id, event),
            HubMessage::Captcha { account_id, request_id, image_b64, .. } => {
                self.solve_captcha_async(account_id, request_id, image_b64);
            }
            HubMessage::Disconnect { account_id } => self.on_hub_disconnect(&account_id),
        }
    }

    fn on_hub_hello(&self, account_id: &str, pid: u32) {
        if !self.desired_run.lock().unwrap().get(account_id).copied().unwrap_or(false) {
            self.send_hub_cmd(account_id, "exit", serde_json::json!({}));
            return;
        }
        {
            let mut rts = self.runtimes.lock().unwrap();
            let rt = rts.entry(account_id.to_string()).or_default();
            rt.account_id = account_id.to_string();
            rt.status = "running".into();
            rt.connected = true;
            if pid > 0 {
                rt.pid = pid;
            }
            rt.last_update_ms = now_unix_ms();
        }
        // Push fresh config + trigger relay if user requested visible mode
        let cfg = self.store.get_settings();
        if let Some(acc) = self.store.get_account(account_id) {
            if let Ok(v) = serde_json::to_value(self.build_bot_profile(&acc, &cfg)) {
                self.send_hub_cmd(account_id, "config_sync", v);
            }
        }
        if self.relay.wants_viewer(account_id) && !self.viewers.is_open(account_id) {
            self.send_hub_cmd(account_id, "open_live_relay", serde_json::json!({}));
        }
        self.last_directives.lock().unwrap().remove(account_id);
        self.reconcile_fleet();
        self.emit_sse_pulse();
    }

    fn on_hub_telemetry(&self, account_id: &str, p: TelemetryPayload) {
        if !self.desired_run.lock().unwrap().get(account_id).copied().unwrap_or(false) {
            return;
        }
        let mut just_entered_world = false;
        {
            let mut rts = self.runtimes.lock().unwrap();
            let rt = rts.entry(account_id.to_string()).or_default();
            if !rt.in_world && p.in_world {
                just_entered_world = true;
            }
            rt.status = "running".into();
            rt.connected = true;
            rt.char_name = p.char_name;
            rt.gender = p.gender;
            rt.map_id = p.map_id;
            rt.map_name = p.map_name;
            rt.zone_id = p.zone_id;
            rt.zone_players = p.zone_players;
            rt.zone_max = p.zone_max;
            rt.hp = p.hp;
            rt.hp_max = p.hp_max;
            rt.mp = p.mp;
            rt.mp_max = p.mp_max;
            rt.power = p.power;
            rt.xu = p.xu;
            rt.luong = p.luong;
            rt.luong_khoa = p.luong_khoa;
            rt.task_id = p.task_id;
            rt.bean_count = p.bean_count;
            rt.deaths = p.deaths;
            rt.state = p.state;
            rt.detail = p.status;
            rt.in_world = p.in_world;
            rt.paused = p.paused;
            rt.last_update_ms = now_unix_ms();
        }
        if just_entered_world {
            if self.relay.wants_viewer(account_id) && !self.viewers.is_open(account_id) {
                self.send_hub_cmd(account_id, "open_live_relay", serde_json::json!({}));
            }
            self.reconcile_fleet();
        }
    }

    fn on_hub_event(&self, account_id: &str, kind: &str, message: &str) {
        match kind {
            "login_heartbeat" => {
                // Keep `connected = true` and never clobber an in-world running state!
                if let Some(rt) = self.runtimes.lock().unwrap().get_mut(account_id) {
                    if !rt.in_world {
                        rt.detail = message.to_string();
                    }
                    rt.last_update_ms = now_unix_ms();
                }
            }
            "relay_ready" => {
                if let Ok(port) = message.trim().parse::<u16>() {
                    if port > 0 {
                        self.relay.set_relay_port(account_id, port);
                        if self.relay.wants_viewer(account_id) {
                            self.spawn_relay_viewer_now(account_id, port);
                        }
                    }
                }
            }
            "relay_reconnecting" => {
                // Preserve `want_viewer = true` across network reconnect so window re-attaches cleanly!
                self.relay.set_relay_port(account_id, 0);
                self.viewers.close_viewer(account_id);
            }
            "relay_detached" => {
                // User closed viewer window `X` or switched to Headless
                self.relay.set_want(account_id, false);
                self.relay.set_relay_port(account_id, 0);
                self.viewers.close_viewer(account_id);
                if let Some(rt) = self.runtimes.lock().unwrap().get_mut(account_id) {
                    rt.headless = true;
                }
                self.viewers.arrange_all_sorted();
                self.emit_sse_pulse();
            }
            "fatal_auth" => {
                self.desired_run.lock().unwrap().insert(account_id.to_string(), false);
                self.relay.clear_account(account_id);
                self.viewers.close_viewer(account_id);
                if let Some(rt) = self.runtimes.lock().unwrap().get_mut(account_id) {
                    rt.status = "error".into();
                    rt.connected = false;
                    rt.last_error = message.to_string();
                    rt.detail = format!("Lỗi tài khoản: {}", message);
                }
                self.add_log("ERR", account_id, &format!("Lỗi đăng nhập (dừng): {}", message));
                self.emit_sse_pulse();
            }
            _ => {}
        }
    }

    fn on_hub_boss_event(&self, account_id: &str, ev: BossOutboundEvent) {
        let cfg = self.store.get_settings();
        let Some(acc) = self.store.get_account(account_id) else {
            return;
        };
        let now_ms = now_unix_ms();
        match ev {
            BossOutboundEvent::BossNotify {
                raw_msg,
                kind,
                boss_name,
                map_name,
                map_id,
                zone_hint,
                killer,
            } => {
                let out = self.coord.lock().unwrap().on_boss_notify(
                    &acc.server_id,
                    &kind,
                    &boss_name,
                    &map_name,
                    map_id,
                    zone_hint,
                    &killer,
                    &raw_msg,
                    &cfg,
                    now_ms,
                );
                self.apply_reconcile_output(out);
                self.reconcile_fleet();
                self.emit_sse_pulse();
            }
            BossOutboundEvent::ZoneScanResult {
                hunt_id,
                map_id,
                zone_id,
                status,
                bosses,
                num_players,
                max_players,
            } => {
                let out = self.coord.lock().unwrap().on_zone_scan_result(
                    &hunt_id,
                    map_id,
                    zone_id,
                    &status,
                    bosses,
                    num_players,
                    max_players,
                    &cfg,
                    now_ms,
                );
                self.apply_reconcile_output(out);
                self.reconcile_fleet();
                self.emit_sse_pulse();
            }
            BossOutboundEvent::BossStatus {
                camp_id,
                map_id,
                zone_id,
                bosses,
                num_players,
                max_players,
                vip_present,
                ..
            } => {
                self.coord.lock().unwrap().on_boss_status(
                    account_id,
                    &camp_id,
                    map_id,
                    zone_id,
                    bosses,
                    num_players,
                    max_players,
                    vip_present,
                    &cfg,
                    now_ms,
                );
                self.reconcile_fleet();
            }
            BossOutboundEvent::BossCleared { camp_id, map_id, zone_id } => {
                let out = self
                    .coord
                    .lock()
                    .unwrap()
                    .on_boss_cleared(&camp_id, map_id, zone_id, &cfg, now_ms);
                self.apply_reconcile_output(out);
                self.reconcile_fleet();
                self.emit_sse_pulse();
            }
            BossOutboundEvent::MapUnreachable {
                map_id,
                required_task_id,
                current_task_id,
            } => {
                if let Some(rt) = self.runtimes.lock().unwrap().get_mut(account_id) {
                    if !rt.unreachable_maps.contains(&map_id) {
                        rt.unreachable_maps.push(map_id);
                    }
                    rt.battle_role = format!("⚠️ Thiếu NV M{}", map_id);
                }
                self.add_log(
                    "WARN",
                    &acc.username,
                    &format!("Không vào được M{} (cần NV#{}, hiện NV#{}) → bỏ qua khỏi đợt này", map_id, required_task_id, current_task_id),
                );
                self.reconcile_fleet();
                self.emit_sse_pulse();
            }
            BossOutboundEvent::CampBossSpotted {
                map_id,
                zone_id,
                bosses,
                num_players,
                max_players,
            } => {
                let out = self.coord.lock().unwrap().on_camp_boss_spotted(
                    &acc.server_id,
                    map_id,
                    zone_id,
                    bosses,
                    num_players,
                    max_players,
                    &cfg,
                    now_ms,
                );
                self.apply_reconcile_output(out);
                self.reconcile_fleet();
                self.emit_sse_pulse();
            }
            BossOutboundEvent::Log { level, message } => {
                self.add_log(&level, &acc.username, &message);
            }
        }
    }

    fn on_hub_disconnect(&self, account_id: &str) {
        self.last_directives.lock().unwrap().remove(account_id);
        if let Some(rt) = self.runtimes.lock().unwrap().get_mut(account_id) {
            rt.connected = false;
            rt.in_world = false;
            if !self.desired_run.lock().unwrap().get(account_id).copied().unwrap_or(false) {
                rt.status = "stopped".into();
                rt.battle_role = "—".into();
            }
        }
        // Immediately trigger reconcile so StandbyReserve fills any dropped lock slot <500ms!
        self.reconcile_fleet();
        self.emit_sse_pulse();
    }

    pub fn on_swarm_exit(&self, account_id: &str, reason: &str) {
        self.relay.clear_account(account_id);
        self.viewers.close_viewer(account_id);
        self.last_directives.lock().unwrap().remove(account_id);
        let wanted = self.desired_run.lock().unwrap().get(account_id).copied().unwrap_or(false);
        if let Some(rt) = self.runtimes.lock().unwrap().get_mut(account_id) {
            rt.connected = false;
            rt.in_world = false;
            rt.pid = 0;
            rt.ram_kb = 0;
            if !wanted || reason.contains("StoppedByControl") {
                rt.status = "stopped".into();
                rt.detail = "Đã dừng".into();
                rt.battle_role = "—".into();
            } else {
                rt.status = "error".into();
                rt.last_error = reason.to_string();
                rt.detail = reason.to_string();
                rt.battle_role = "Lỗi".into();
            }
        }
        self.reconcile_fleet();
        self.emit_sse_pulse();
    }
}
