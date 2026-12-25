pub mod boss_camp;
pub mod boss_coord;
pub mod boss_reconcile;
pub mod events;
pub mod ops;
pub mod relay_viewer;

#[cfg(test)]
mod boss_coord_tests;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::broadcast;

use nro_swarm::bot::profile::BossBotProfile;

use crate::captcha;
use crate::hub::{Hub, HubMessage};
use crate::manager::boss_coord::{BossCoordinator, OnlineAccountInfo, ReconcileOutput};
use crate::manager::relay_viewer::RelayViewerState;
use crate::model::{
    now_unix_ms, Account, AccountRow, AppSettings, FleetBossSnapshot, LogEntry, RuntimeStatus,
};
use crate::notify::TelegramClient;
use crate::shard_pool::ShardPool;
use crate::store::Store;
use crate::viewer_proc::ViewerManager;
use crate::win32::util;

const MAX_LOGS: usize = 300;

pub struct Manager {
    pub store: Arc<Store>,
    pub hub: Mutex<Option<Arc<Hub>>>,
    pub shards: Mutex<Option<Arc<ShardPool>>>,
    pub viewers: Arc<ViewerManager>,
    pub relay: Arc<RelayViewerState>,
    pub coord: Mutex<BossCoordinator>,
    pub runtimes: Mutex<HashMap<String, RuntimeStatus>>,
    pub desired_run: Mutex<HashMap<String, bool>>,
    pub session_gen: Mutex<HashMap<String, u64>>,
    pub last_directives: Mutex<HashMap<String, String>>, // JSON hash to avoid redundant TX spam
    pub sticky_buckets: Mutex<HashMap<usize, String>>,
    pub logs: Mutex<VecDeque<LogEntry>>,
    pub log_seq: Mutex<u64>,
    pub telegram: Arc<TelegramClient>,
    pub captcha_busy: Mutex<HashMap<String, i64>>,
    pub sse_tx: broadcast::Sender<String>,
    pub base_dir: PathBuf,
}

impl Manager {
    pub fn new(base_dir: PathBuf, store: Arc<Store>) -> Arc<Self> {
        let (sse_tx, _) = broadcast::channel::<String>(64);
        let mgr = Arc::new(Self {
            store,
            hub: Mutex::new(None),
            shards: Mutex::new(None),
            viewers: Arc::new(ViewerManager::new(base_dir.clone())),
            relay: Arc::new(RelayViewerState::default()),
            coord: Mutex::new(BossCoordinator::default()),
            runtimes: Mutex::new(HashMap::new()),
            desired_run: Mutex::new(HashMap::new()),
            session_gen: Mutex::new(HashMap::new()),
            last_directives: Mutex::new(HashMap::new()),
            sticky_buckets: Mutex::new(HashMap::new()),
            logs: Mutex::new(VecDeque::with_capacity(MAX_LOGS)),
            log_seq: Mutex::new(1),
            telegram: Arc::new(TelegramClient::new()),
            captcha_busy: Mutex::new(HashMap::new()),
            sse_tx,
            base_dir: base_dir.clone(),
        });

        let m_hub = Arc::downgrade(&mgr);
        let hub = Hub::new(Arc::new(move |msg: HubMessage| {
            if let Some(m) = m_hub.upgrade() {
                m.handle_hub_message(msg);
            }
        }));
        *mgr.hub.lock().unwrap() = Some(hub);

        let m_sh = Arc::downgrade(&mgr);
        let shards = Arc::new(ShardPool::new(
            base_dir,
            Arc::new(move |aid: String, reason: String| {
                if let Some(m) = m_sh.upgrade() {
                    m.on_swarm_exit(&aid, &reason);
                }
            }),
        ));
        *mgr.shards.lock().unwrap() = Some(shards);

        mgr
    }

    pub async fn start_services(self: &Arc<Self>) -> Result<u16, String> {
        let preferred_hub = self.store.get_settings().hub_port as u16;
        let hub = self.hub.lock().unwrap().clone().ok_or("hub uninitialized")?;
        let port = hub.start(preferred_hub).await?;

        // Supervisor loop (500ms reconcile + RAM stats + SSE pulse)
        let m = self.clone();
        tokio::spawn(async move {
            let mut tick_count: u64 = 0;
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                tick_count = tick_count.wrapping_add(1);
                m.reconcile_fleet();
                if tick_count % 4 == 0 {
                    m.refresh_ram_metrics();
                }
                if tick_count % 2 == 0 {
                    m.emit_sse_pulse();
                }
            }
        });
        Ok(port)
    }

    pub fn hub_port(&self) -> u16 {
        self.hub
            .lock()
            .unwrap()
            .as_ref()
            .map(|h| h.port())
            .unwrap_or(20368)
    }

    pub fn send_hub_cmd(&self, account_id: &str, cmd: &str, data: serde_json::Value) -> bool {
        self.hub
            .lock()
            .unwrap()
            .as_ref()
            .map(|h| h.send_to(account_id, cmd, data))
            .unwrap_or(false)
    }

    pub fn is_hub_connected(&self, account_id: &str) -> bool {
        self.hub
            .lock()
            .unwrap()
            .as_ref()
            .map(|h| h.is_connected(account_id))
            .unwrap_or(false)
    }

    pub fn add_log(&self, level: &str, source: &str, message: &str) {
        let mut seq = self.log_seq.lock().unwrap();
        let id = *seq;
        *seq = id.wrapping_add(1);
        let mut g = self.logs.lock().unwrap();
        if g.len() >= MAX_LOGS {
            g.pop_back();
        }
        g.push_front(LogEntry {
            id,
            ts_ms: now_unix_ms(),
            level: level.to_string(),
            source: source.to_string(),
            message: message.to_string(),
        });
    }

    pub fn get_logs(&self) -> Vec<LogEntry> {
        self.logs.lock().unwrap().iter().cloned().collect()
    }

    pub fn clear_logs(&self) {
        self.logs.lock().unwrap().clear();
    }

    pub fn build_bot_profile(&self, acc: &Account, cfg: &AppSettings) -> BossBotProfile {
        let mut vip_names = cfg.vip_names.clone();
        // Auto-include in-tool VIP account char names once known
        {
            let rts = self.runtimes.lock().unwrap();
            for a in self.store.get_accounts() {
                if a.role == "vip" {
                    if let Some(rt) = rts.get(&a.id) {
                        if !rt.char_name.is_empty() && !vip_names.iter().any(|v| v.eq_ignore_ascii_case(&rt.char_name)) {
                            vip_names.push(rt.char_name.clone());
                        }
                    }
                }
            }
        }
        BossBotProfile {
            role: acc.role.clone(),
            wait_map_id: cfg.wait_map_id,
            vip_names,
            attack_skill_ids: cfg.attack_skill_ids.clone(),
            use_shield: cfg.use_shield,
            use_buffs: cfg.use_buffs,
            eat_bean: cfg.eat_bean,
            eat_bean_hp_pct: cfg.eat_bean_hp_pct,
            eat_bean_mp_pct: cfg.eat_bean_mp_pct,
            auto_loot_boss: cfg.auto_loot_boss,
            stop_hp_pct: cfg.stop_hp_pct,
            eco_mode: cfg.eco_mode.clone(),
            use_capsule: cfg.use_capsule,
        }
    }

    pub fn broadcast_config_sync(&self) {
        let cfg = self.store.get_settings();
        for acc in self.store.get_accounts() {
            if self.is_hub_connected(&acc.id) {
                let prof = self.build_bot_profile(&acc, &cfg);
                if let Ok(v) = serde_json::to_value(prof) {
                    self.send_hub_cmd(&acc.id, "config_sync", v);
                }
            }
        }
    }

    pub fn apply_reconcile_output(&self, out: ReconcileOutput) {
        let cfg = self.store.get_settings();
        for (lvl, src, msg) in out.logs {
            self.add_log(&lvl, &src, &msg);
        }
        if cfg.telegram_enabled && !cfg.telegram_bot_token.is_empty() && !cfg.telegram_chat_id.is_empty() {
            for (dkey, html) in out.telegram_alerts {
                let tg = self.telegram.clone();
                let tok = cfg.telegram_bot_token.clone();
                let cid = cfg.telegram_chat_id.clone();
                std::thread::spawn(move || {
                    let _ = tg.send(&tok, &cid, &dkey, Duration::from_secs(20), &html);
                });
            }
        }
        {
            let mut rts = self.runtimes.lock().unwrap();
            for (aid, role_lbl) in out.battle_roles {
                if let Some(rt) = rts.get_mut(&aid) {
                    rt.battle_role = role_lbl;
                }
            }
        }
        let mut cache = self.last_directives.lock().unwrap();
        for (aid, dir) in out.directives {
            if let Ok(val) = serde_json::to_value(&dir) {
                let sig = val.to_string();
                let changed = cache.get(&aid).map(|s| s != &sig).unwrap_or(true);
                if changed && self.send_hub_cmd(&aid, "boss_directive", val) {
                    cache.insert(aid, sig);
                }
            }
        }
    }

    pub fn reconcile_fleet(&self) {
        let cfg = self.store.get_settings();
        let accounts = self.store.get_accounts();
        let online: Vec<OnlineAccountInfo> = {
            let rts = self.runtimes.lock().unwrap();
            accounts
                .iter()
                .filter_map(|a| {
                    let rt = rts.get(&a.id)?;
                    if !rt.connected || rt.status != "running" {
                        return None;
                    }
                    Some(OnlineAccountInfo {
                        account_id: a.id.clone(),
                        username: a.username.clone(),
                        char_name: rt.char_name.clone(),
                        server_id: a.server_id.clone(),
                        role: a.role.clone(),
                        map_id: rt.map_id,
                        zone_id: rt.zone_id,
                        in_world: rt.in_world,
                        is_die: rt.hp <= 0 && rt.in_world,
                        unreachable_maps: rt.unreachable_maps.clone(),
                    })
                })
                .collect()
        };
        let now_ms = now_unix_ms();
        let plan = self.coord.lock().unwrap().reconcile(&online, &cfg, now_ms);
        self.apply_reconcile_output(plan);
    }

    pub fn refresh_ram_metrics(&self) {
        let shards = self.shards.lock().unwrap().clone();
        let mut shard_ram: HashMap<u32, (u64, usize)> = HashMap::new();
        if let Some(sp) = shards {
            for (pid, cnt) in sp.shard_pids_with_counts() {
                let (kb, _) = util::get_process_memory_kb(pid);
                shard_ram.insert(pid, (kb.max(0) as u64, cnt.max(1)));
            }
        }
        let mut rts = self.runtimes.lock().unwrap();
        for (aid, rt) in rts.iter_mut() {
            if rt.status == "stopped" {
                rt.ram_kb = 0;
                continue;
            }
            let mut kb = 0u64;
            if let Some(&(tot, cnt)) = shard_ram.get(&rt.pid) {
                kb += tot / (cnt as u64);
            }
            let vpid = self.viewers.get_pid(aid);
            if vpid > 0 {
                let (vkb, _) = util::get_process_memory_kb(vpid);
                kb += vkb.max(0) as u64;
            }
            rt.ram_kb = kb;
        }
    }

    pub fn build_rows_and_fleet(&self) -> (Vec<AccountRow>, FleetBossSnapshot) {
        let cfg = self.store.get_settings();
        let accs = self.store.get_accounts();
        let rts = self.runtimes.lock().unwrap();
        let mut rows = Vec::with_capacity(accs.len());
        let mut total_online = 0usize;
        let mut total_visible = 0usize;
        let mut total_headless = 0usize;
        let mut total_kb = 0u64;

        for mut acc in accs {
            let mut rt = rts.get(&acc.id).cloned().unwrap_or_else(|| RuntimeStatus {
                account_id: acc.id.clone(),
                status: "stopped".into(),
                battle_role: "—".into(),
                ..Default::default()
            });
            let viewer_open = self.viewers.is_open(&acc.id);
            rt.headless = !viewer_open && !self.relay.wants_viewer(&acc.id);
            if rt.status == "running" || rt.status == "starting" {
                total_online += 1;
                if rt.headless {
                    total_headless += 1;
                } else {
                    total_visible += 1;
                }
                total_kb = total_kb.saturating_add(rt.ram_kb);
            }
            acc.password.clear(); // NEVER leak passwords to Web UI!
            rows.push(AccountRow { account: acc, runtime: rt });
        }
        drop(rts);

        let (hunts, campaigns, camp_summary, radar) = self.coord.lock().unwrap().build_views(&cfg, now_unix_ms());
        let fleet = FleetBossSnapshot {
            hunts,
            campaigns,
            camp_summary,
            radar,
            total_online,
            total_visible,
            total_headless,
            total_ram_mb: (total_kb as f64) / 1024.0,
        };
        (rows, fleet)
    }

    pub fn emit_sse_pulse(&self) {
        let _ = self.sse_tx.send("tick".into());
    }

    pub fn solve_captcha_async(self: &Arc<Self>, account_id: String, request_id: String, image_b64: String) {
        let cfg = self.store.get_settings();
        if cfg.captcha_api_key.trim().is_empty() {
            self.add_log("WARN", &account_id, "Gặp Captcha nhưng chưa cấu hình API Key");
            return;
        }
        let now = now_unix_ms();
        {
            let mut busy = self.captcha_busy.lock().unwrap();
            if let Some(&prev) = busy.get(&account_id) {
                if now - prev < 15_000 {
                    return;
                }
            }
            busy.insert(account_id.clone(), now);
        }
        let mgr = self.clone();
        let key = cfg.captcha_api_key.clone();
        let url = cfg.captcha_api_url.clone();
        std::thread::spawn(move || {
            match captcha::solve_base64(&url, &key, &image_b64) {
                Ok((ans, _ms)) if !ans.trim().is_empty() => {
                    mgr.send_hub_cmd(
                        &account_id,
                        "captcha_answer",
                        serde_json::json!({ "request_id": request_id, "answer": ans.trim() }),
                    );
                    mgr.add_log("INFO", &account_id, &format!("Đã giải Captcha: {}", ans.trim()));
                }
                Ok(_) => mgr.add_log("WARN", &account_id, "Captcha trả kết quả trống"),
                Err((e, _)) => mgr.add_log("WARN", &account_id, &format!("Lỗi giải Captcha: {}", e)),
            }
            mgr.captcha_busy.lock().unwrap().remove(&account_id);
        });
    }
}
