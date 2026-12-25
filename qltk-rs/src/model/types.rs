use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerConfig {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ProxyItem {
    pub id: String,
    #[serde(default = "default_socks5", rename = "type")]
    pub r#type: String, // "socks5" | "http"
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: i32,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub raw: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub ping_ms: i64,
    #[serde(default)]
    pub last_check_at: i64,
}

fn default_socks5() -> String { "socks5".into() }
fn default_role_worker() -> String { "worker".into() }
fn default_true() -> bool { true }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub username: String,
    pub password: String,
    pub server_id: String,
    #[serde(default = "default_role_worker")]
    pub role: String, // "worker" | "vip" | "scout"
    #[serde(default)]
    pub proxy_id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct RuntimeStatus {
    pub account_id: String,
    pub status: String, // "stopped" | "starting" | "running" | "error"
    pub connected: bool,
    pub headless: bool,
    pub pid: u32,
    pub char_name: String,
    pub gender: i8,
    pub map_id: i32,
    pub map_name: String,
    pub zone_id: i8,
    pub zone_players: usize,
    pub zone_max: i8,
    pub hp: i64,
    pub hp_max: i64,
    pub mp: i64,
    pub mp_max: i64,
    pub power: i64,
    pub xu: i64,
    pub luong: i32,
    pub luong_khoa: i32,
    pub task_id: i16,
    pub bean_count: i32,
    pub deaths: u32,
    pub state: String,
    pub detail: String,
    pub battle_role: String, // "Chờ" | "Quét Kx" | "Kẹp Khu" | "Dự Bị" | "Nhả Slot" | "Đấm Boss" | "Thiếu NV"
    pub proxy_label: String,
    pub ram_kb: u64,
    pub last_error: String,
    pub last_update_ms: i64,
    pub started_at_ms: i64,
    pub in_world: bool,
    pub paused: bool,
    pub unreachable_maps: Vec<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: u64,
    pub ts_ms: i64,
    pub level: String, // "INFO" | "WARN" | "ERR" | "BOSS"
    pub source: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomBossRule {
    pub id: String,
    pub name: String,
    pub name_patterns: Vec<String>,
    #[serde(default)]
    pub map_ids: Vec<u16>,
    #[serde(default = "default_true")]
    pub require_notify: bool,
    #[serde(default = "default_scan_interval")]
    pub scan_interval_sec: u64,
    #[serde(default)]
    pub multi_phase: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_scan_interval() -> u64 { 90 }
fn default_op_mode() -> String { "lock".into() }
fn default_ui_port() -> i32 { 20369 }
fn default_hub_port() -> i32 { 20368 }
fn default_max_tabs() -> i32 { 20 }
fn default_launch_delay() -> i32 { 1500 }
fn default_proxy_mode() -> String { "direct".into() }
fn default_max_per_proxy() -> i32 { 5 }
fn default_vip_reserve() -> i32 { 1 }
fn default_phase_grace() -> u64 { 15 }
fn default_hunt_ttl() -> u64 { 60 }
fn default_sweep_passes() -> u8 { 1 }
fn default_bean_hp() -> i32 { 45 }
fn default_bean_mp() -> i32 { 20 }
fn default_theme() -> String { "dark".into() }
fn default_eco() -> String { "grid".into() }
fn default_wait_map() -> i32 { -1 }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_op_mode")]
    pub operation_mode: String, // "lock" | "fight" | "radar"
    #[serde(default)]
    pub enabled_presets: Vec<String>,
    #[serde(default)]
    pub custom_bosses: Vec<CustomBossRule>,
    #[serde(default = "default_true")]
    pub only_notify_bosses: bool,
    #[serde(default)]
    pub vip_names: Vec<String>,
    #[serde(default = "default_vip_reserve")]
    pub vip_reserve_slots: i32,
    #[serde(default = "default_phase_grace")]
    pub phase_grace_sec: u64,
    #[serde(default = "default_hunt_ttl")]
    pub hunt_ttl_sec: u64,
    #[serde(default = "default_sweep_passes")]
    pub max_sweep_passes: u8,
    #[serde(default)]
    pub stop_hp_pct: i32,
    #[serde(default = "default_true")]
    pub auto_loot_boss: bool,
    #[serde(default = "default_true")]
    pub keep_safe_corner: bool,
    #[serde(default = "default_true")]
    pub use_shield: bool,
    #[serde(default = "default_true")]
    pub use_buffs: bool,
    #[serde(default = "default_true")]
    pub eat_bean: bool,
    #[serde(default = "default_bean_hp")]
    pub eat_bean_hp_pct: i32,
    #[serde(default = "default_bean_mp")]
    pub eat_bean_mp_pct: i32,
    #[serde(default = "default_wait_map")]
    pub wait_map_id: i32,
    #[serde(default)]
    pub attack_skill_ids: Vec<i8>,
    #[serde(default = "default_true")]
    pub use_capsule: bool,
    #[serde(default)]
    pub active_watch_enabled: bool,
    #[serde(default = "default_scan_interval")]
    pub active_watch_interval_sec: u64,
    #[serde(default = "default_true")]
    pub auto_lock_on_find: bool,
    #[serde(default)]
    pub camp_enabled: bool,
    #[serde(default)]
    pub camp_map_ids: Vec<u16>,

    // Fleet & Proxy
    #[serde(default = "default_max_tabs")]
    pub max_tabs: i32,
    #[serde(default = "default_launch_delay")]
    pub launch_delay_ms: i32,
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String, // "direct" | "rotating" | "static"
    #[serde(default)]
    pub rotating_proxy_raw: String,
    #[serde(default = "default_socks5")]
    pub rotating_proxy_type: String,
    #[serde(default = "default_max_per_proxy")]
    pub rotating_acc_per_ip: i32, // 1 or 5
    #[serde(default = "default_max_per_proxy")]
    pub static_max_acc_per_ip: i32,

    // Captcha & Telegram
    #[serde(default)]
    pub captcha_api_key: String,
    #[serde(default)]
    pub captcha_api_url: String,
    #[serde(default)]
    pub telegram_bot_token: String,
    #[serde(default)]
    pub telegram_chat_id: String,
    #[serde(default = "default_true")]
    pub telegram_enabled: bool,

    // UI
    #[serde(default = "default_ui_port")]
    pub ui_port: i32,
    #[serde(default = "default_hub_port")]
    pub hub_port: i32,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub privacy_mode: bool,
    #[serde(default = "default_eco")]
    pub eco_mode: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            operation_mode: "lock".into(),
            enabled_presets: vec![
                "tdst_fide".into(),
                "fide".into(),
                "android_19_20".into(),
                "pic_poc_kk".into(),
                "xen".into(),
                "black_goku".into(),
            ],
            custom_bosses: Vec::new(),
            only_notify_bosses: true,
            vip_names: Vec::new(),
            vip_reserve_slots: 1,
            phase_grace_sec: 15,
            hunt_ttl_sec: 60,
            max_sweep_passes: 1,
            stop_hp_pct: 0,
            auto_loot_boss: true,
            keep_safe_corner: true,
            use_shield: true,
            use_buffs: true,
            eat_bean: true,
            eat_bean_hp_pct: 45,
            eat_bean_mp_pct: 20,
            wait_map_id: -1,
            attack_skill_ids: Vec::new(),
            use_capsule: true,
            active_watch_enabled: false,
            active_watch_interval_sec: 90,
            auto_lock_on_find: true,
            camp_enabled: false,
            camp_map_ids: Vec::new(),
            max_tabs: 20,
            launch_delay_ms: 1500,
            proxy_mode: "direct".into(),
            rotating_proxy_raw: String::new(),
            rotating_proxy_type: "socks5".into(),
            rotating_acc_per_ip: 5,
            static_max_acc_per_ip: 5,
            captcha_api_key: String::new(),
            captcha_api_url: String::new(),
            telegram_bot_token: String::new(),
            telegram_chat_id: String::new(),
            telegram_enabled: true,
            ui_port: 20369,
            hub_port: 20368,
            theme: "dark".into(),
            privacy_mode: false,
            eco_mode: "grid".into(),
        }
    }
}

impl AppSettings {
    pub fn normalize(&mut self) {
        if !matches!(self.operation_mode.as_str(), "lock" | "fight" | "radar") {
            self.operation_mode = "lock".into();
        }
        if !matches!(self.proxy_mode.as_str(), "direct" | "rotating" | "static") {
            self.proxy_mode = "direct".into();
        }
        if !matches!(self.rotating_proxy_type.as_str(), "socks5" | "http") {
            self.rotating_proxy_type = "socks5".into();
        }
        self.rotating_acc_per_ip = if self.rotating_acc_per_ip <= 1 { 1 } else { self.rotating_acc_per_ip.clamp(1, 20) };
        self.static_max_acc_per_ip = self.static_max_acc_per_ip.clamp(1, 20);
        self.vip_reserve_slots = self.vip_reserve_slots.clamp(0, 10);
        self.phase_grace_sec = self.phase_grace_sec.clamp(0, 120);
        self.hunt_ttl_sec = self.hunt_ttl_sec.clamp(15, 300);
        self.max_sweep_passes = self.max_sweep_passes.clamp(1, 3);
        self.stop_hp_pct = self.stop_hp_pct.clamp(0, 90);
        self.eat_bean_hp_pct = self.eat_bean_hp_pct.clamp(5, 95);
        self.eat_bean_mp_pct = self.eat_bean_mp_pct.clamp(5, 95);
        self.max_tabs = self.max_tabs.clamp(1, 120);
        self.launch_delay_ms = self.launch_delay_ms.clamp(300, 15_000);
        self.active_watch_interval_sec = self.active_watch_interval_sec.clamp(20, 600);
        if self.ui_port < 1024 || self.ui_port > 65535 {
            self.ui_port = 20369;
        }
        if self.hub_port < 1024 || self.hub_port > 65535 {
            self.hub_port = 20368;
        }
        if !matches!(self.theme.as_str(), "dark" | "light") {
            self.theme = "dark".into();
        }
        if !matches!(self.eco_mode.as_str(), "full" | "lite" | "grid" | "blackout") {
            self.eco_mode = "grid".into();
        }
        self.vip_names = self
            .vip_names
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let mut seen_camp = std::collections::HashSet::new();
        self.camp_map_ids.retain(|&mid| mid <= 250 && seen_camp.insert(mid));
        if self.camp_map_ids.len() > 16 {
            self.camp_map_ids.truncate(16);
        }
    }
}
