use serde::{Deserialize, Serialize};
use nro_swarm::bot::boss_catalog::BossPresetMeta;
use nro_swarm::bot::profile::BossSighting;

use crate::model::{Account, AppSettings, LogEntry, ProxyItem, RuntimeStatus, ServerConfig};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RadarEntry {
    pub id: String,
    pub ts_ms: i64,
    pub server_id: String,
    pub boss_name: String,
    pub group_id: String,
    pub group_label: String,
    pub map_id: i32,
    pub map_name: String,
    pub zone_id: i8, // -1 if unknown yet
    pub status: String, // "notified" | "sweeping" | "found" | "locked" | "fighting" | "killed" | "missed" | "expired"
    pub killer: String,
    pub hp: i64,
    pub max_hp: i64,
    pub num_players: i8,
    pub max_players: i8,
    pub raw_msg: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActiveHuntView {
    pub hunt_id: String,
    pub server_id: String,
    pub boss_name: String,
    pub group_id: String,
    pub group_label: String,
    pub map_id: u16,
    pub map_name: String,
    pub started_ms: i64,
    pub ttl_sec: u64,
    pub elapsed_sec: u64,
    pub pass: u8,
    pub max_passes: u8,
    pub zones_total: usize,
    pub zones_empty: usize,
    pub zones_full: usize,
    pub zones_assigned: usize,
    pub workers_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActiveCampaignView {
    pub camp_id: String,
    pub server_id: String,
    pub mode: String, // "lock" | "fight" | "radar"
    pub manual: bool,
    pub group_id: String,
    pub label: String,
    pub map_id: u16,
    pub map_name: String,
    pub zone_id: i8,
    pub num_players: i8,
    pub max_players: i8,
    pub target_inside: usize,
    pub inside_count: usize,
    pub standby_count: usize,
    pub yielding_count: usize,
    pub vip_present: Vec<String>,
    pub vip_reserve_slots: i32,
    pub yield_remaining_sec: i64,
    pub phase_grace_remaining_sec: i64,
    pub stop_hp_pct: i32,
    pub bosses: Vec<BossSighting>,
    pub started_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountRow {
    pub account: Account,
    pub runtime: RuntimeStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CampMapSummary {
    pub server_id: String,
    pub map_id: u16,
    pub map_name: String,
    pub accounts_count: usize,
    pub zones: Vec<i8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FleetBossSnapshot {
    pub hunts: Vec<ActiveHuntView>,
    pub campaigns: Vec<ActiveCampaignView>,
    pub camp_summary: Vec<CampMapSummary>,
    pub radar: Vec<RadarEntry>,
    pub total_online: usize,
    pub total_visible: usize,
    pub total_headless: usize,
    pub total_ram_mb: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LiveSnapshot {
    pub ts_ms: i64,
    pub rows: Vec<AccountRow>,
    pub fleet: FleetBossSnapshot,
    pub logs: Vec<LogEntry>,
    pub ui_port: i32,
    pub hub_port: i32,
    pub version: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct BootstrapPayload {
    pub version: String,
    pub ui_port: i32,
    pub hub_port: i32,
    pub settings: AppSettings,
    pub servers: Vec<ServerConfig>,
    pub presets: &'static [BossPresetMeta],
    pub proxies: Vec<ProxyItem>,
    pub rows: Vec<AccountRow>,
    pub fleet: FleetBossSnapshot,
    pub logs: Vec<LogEntry>,
}
