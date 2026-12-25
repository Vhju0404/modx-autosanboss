//! Fleet Boss Coordinator (`BossCoordinator`):
//! Pure, deterministic, multi-server state machine coordinating:
//! - Instant `cmd=93` dedupe + TDST Fide vs Namec separation + 4-layer anti-infinite-loop sweep
//! - Anti-grief Zone Lock (`target_inside = max_players - missing_vip - yield_extra`)
//! - Reserve Pool `<1s` slot replacement when any locked clone dies/disconnects
//! - 1-click `Yield 1 Slot (15s)`, `Switch Mode Hot (Lock <-> Fight / Finish)`, `Manual Lock/Fight`
//! - Multi-phase `phase_grace_sec` hold for TDST/Fide/Xên/Android/Cooler/Black Goku

use std::collections::{HashMap, HashSet, VecDeque};

use nro_swarm::bot::boss_catalog::{
    boss_name_matches, find_preset, map_name_static, norm_words, BOSS_PRESETS,
};
use nro_swarm::bot::profile::{BossDirective, BossSighting};

use crate::model::{AppSettings, CampMapSummary, CustomBossRule, RadarEntry};

const MAX_RADAR_ENTRIES: usize = 80;
const NOTIFY_DEDUPE_MS: i64 = 15_000;
pub(crate) const ASSIGN_TIMEOUT_MS: i64 = 12_000;
pub(crate) const DEFAULT_SWEEP_ZONES: &[i8] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19];

#[derive(Clone, Debug)]
pub struct OnlineAccountInfo {
    pub account_id: String,
    pub username: String,
    pub char_name: String,
    pub server_id: String,
    pub role: String, // "worker" | "vip" | "scout"
    pub map_id: i32,
    pub zone_id: i8,
    pub in_world: bool,
    pub is_die: bool,
    pub unreachable_maps: Vec<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZoneScanState {
    Pending,
    Assigned,
    Empty,
    Full,
}

#[derive(Clone, Debug)]
pub(crate) struct ZoneSlot {
    pub zone_id: i8,
    pub state: ZoneScanState,
    pub assigned_to: Option<String>,
    pub assigned_ms: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct ActiveHunt {
    pub hunt_id: String,
    pub server_id: String,
    pub boss_name: String,
    pub group_id: String,
    pub group_label: String,
    pub target_names: Vec<String>,
    pub multi_phase: bool,
    pub map_id: u16,
    pub started_ms: i64,
    pub ttl_sec: u64,
    pub pass: u8,
    pub max_passes: u8,
    pub zones: Vec<ZoneSlot>,
    pub radar_id: String,
}

#[derive(Clone, Debug)]
pub(crate) struct ActiveCampaign {
    pub camp_id: String,
    pub server_id: String,
    pub mode: String, // "lock" | "fight" | "radar"
    pub manual: bool,
    pub group_id: String,
    pub label: String,
    pub target_names: Vec<String>,
    pub multi_phase: bool,
    pub map_id: u16,
    pub zone_id: i8,
    pub num_players: i8,
    pub max_players: i8,
    pub stop_hp_pct: i32,
    pub started_ms: i64,
    pub inside_ids: Vec<String>,
    pub standby_ids: Vec<String>,
    pub yield_acc_id: Option<String>,
    pub yield_until_ms: i64,
    pub vip_present: HashSet<String>,
    pub vip_present_by_acc: HashMap<String, Vec<String>>,
    pub bosses: Vec<BossSighting>,
    pub last_boss_seen_ms: i64,
    pub phase_grace_until_ms: i64,
    pub radar_id: String,
}

#[derive(Default)]
pub struct ReconcileOutput {
    pub directives: HashMap<String, BossDirective>,
    pub battle_roles: HashMap<String, String>,
    pub logs: Vec<(String, String, String)>, // (level, source, msg)
    pub telegram_alerts: Vec<(String, String)>, // (dedup_key, html_msg)
}

#[derive(Default)]
pub struct BossCoordinator {
    pub(crate) next_seq: u64,
    pub(crate) dedupe_notify: HashMap<String, i64>,
    pub(crate) hunts: Vec<ActiveHunt>,
    pub(crate) campaigns: Vec<ActiveCampaign>,
    pub(crate) radar: VecDeque<RadarEntry>,
    pub(crate) custom_next_scan_ms: HashMap<String, i64>,
    pub(crate) camp_summary: Vec<CampMapSummary>,
}

/// Exact VIP-aware slot capacity formula (SSOT):
/// - Holds `max_players - missing_vip - yield_extra` clones inside the zone.
/// - The instant VIP enters (`vip_present >= vip_reserve`), `missing_vip = 0` -> hard locks `max_players` (`15/15`)!
pub fn compute_target_inside(
    mode: &str,
    max_players: i8,
    vip_present_count: usize,
    vip_reserve_slots: i32,
    yield_active: bool,
) -> usize {
    if mode == "radar" {
        return 1;
    }
    let cap = (max_players.max(1) as usize).min(30);
    if mode == "fight" {
        let missing = (vip_reserve_slots.max(0) as usize).saturating_sub(vip_present_count);
        return cap.saturating_sub(missing).max(1);
    }
    let missing_vip = (vip_reserve_slots.max(0) as usize).saturating_sub(vip_present_count);
    let extra = if yield_active && missing_vip == 0 { 1 } else { 0 };
    cap.saturating_sub(missing_vip + extra).max(1)
}

pub(crate) struct MatchedRule {
    pub(crate) group_id: String,
    pub(crate) group_label: String,
    pub(crate) target_names: Vec<String>,
    pub(crate) multi_phase: bool,
}

pub(crate) fn match_boss_spawn(boss_name: &str, map_id: i32, settings: &AppSettings) -> Option<MatchedRule> {
    if map_id < 0 {
        return None;
    }
    let mid = map_id as u16;
    // 1. Check built-in presets (enforces strict disjoint map sets for `tdst_fide` vs `tdst_namec`!)
    for pid in &settings.enabled_presets {
        let Some(p) = find_preset(pid) else { continue };
        if !p.allowed_maps.is_empty() && !p.allowed_maps.contains(&mid) {
            continue;
        }
        if p.name_patterns.iter().any(|pat| boss_name_matches(boss_name, pat)) {
            return Some(MatchedRule {
                group_id: p.id.to_string(),
                group_label: p.label.to_string(),
                target_names: p.name_patterns.iter().map(|s| (*s).to_string()).collect(),
                multi_phase: p.multi_phase,
            });
        }
    }
    // 2. Check user-defined custom boss rules
    for rule in &settings.custom_bosses {
        if !rule.enabled {
            continue;
        }
        if !rule.map_ids.is_empty() && !rule.map_ids.contains(&mid) {
            continue;
        }
        if rule.name_patterns.iter().any(|pat| boss_name_matches(boss_name, pat)) {
            return Some(MatchedRule {
                group_id: rule.id.clone(),
                group_label: rule.name.clone(),
                target_names: rule.name_patterns.clone(),
                multi_phase: rule.multi_phase,
            });
        }
    }
    None
}

pub(crate) fn classify_radar_group(boss_name: &str, map_id: i32) -> (String, String) {
    if map_id >= 0 {
        let mid = map_id as u16;
        for p in BOSS_PRESETS {
            if !p.allowed_maps.is_empty() && !p.allowed_maps.contains(&mid) {
                continue;
            }
            if p.name_patterns.iter().any(|pat| boss_name_matches(boss_name, pat)) {
                return (p.id.to_string(), p.label.to_string());
            }
        }
    }
    ("other".into(), "Boss Tự Do".into())
}

impl BossCoordinator {
    pub(crate) fn next_id(&mut self, prefix: &str) -> String {
        self.next_seq = self.next_seq.wrapping_add(1);
        format!("{}_{}", prefix, self.next_seq)
    }

    pub(crate) fn push_radar(&mut self, entry: RadarEntry) {
        if self.radar.len() >= MAX_RADAR_ENTRIES {
            self.radar.pop_back();
        }
        self.radar.push_front(entry);
    }

    pub(crate) fn update_radar_status(&mut self, radar_id: &str, status: &str, zone_id: Option<i8>, hp: Option<(i64, i64)>, players: Option<(i8, i8)>, killer: Option<&str>) {
        if let Some(r) = self.radar.iter_mut().find(|r| r.id == radar_id) {
            r.status = status.to_string();
            if let Some(z) = zone_id { r.zone_id = z; }
            if let Some((h, mh)) = hp { r.hp = h; r.max_hp = mh; }
            if let Some((np, mp)) = players { r.num_players = np; r.max_players = mp; }
            if let Some(k) = killer { r.killer = k.to_string(); }
        }
    }

    /// Process raw `cmd=93` boss broadcast (deduped across all sockets on the same server).
    #[allow(clippy::too_many_arguments)]
    pub fn on_boss_notify(
        &mut self,
        server_id: &str,
        kind: &str,
        boss_name: &str,
        map_name: &str,
        map_id: i32,
        zone_hint: i8,
        killer: &str,
        raw_msg: &str,
        settings: &AppSettings,
        now_ms: i64,
    ) -> ReconcileOutput {
        let mut out = ReconcileOutput::default();
        let srv = server_id.to_ascii_lowercase();
        let dedupe_key = format!("{}|{}|{}|{}", srv, kind, norm_words(boss_name), map_id);
        self.dedupe_notify.retain(|_, ts| now_ms - *ts < NOTIFY_DEDUPE_MS * 2);
        if let Some(&prev) = self.dedupe_notify.get(&dedupe_key) {
            if now_ms - prev < NOTIFY_DEDUPE_MS {
                return out;
            }
        }
        self.dedupe_notify.insert(dedupe_key, now_ms);

        if kind == "kill" {
            // Update matching radar entry
            for r in &mut self.radar {
                if r.server_id.eq_ignore_ascii_case(&srv)
                    && boss_name_matches(&r.boss_name, boss_name)
                    && !matches!(r.status.as_str(), "killed" | "missed" | "expired")
                {
                    r.status = "killed".into();
                    r.killer = killer.to_string();
                    break;
                }
            }
            // Cancel blind sweeps matching this boss name on the same server (0 wasted zone hops!).
            // NEVER cancel an active campaign that already has live eyes seeing the boss!
            let before = self.hunts.len();
            self.hunts.retain(|h| {
                if h.server_id.eq_ignore_ascii_case(&srv) && boss_name_matches(&h.boss_name, boss_name) {
                    out.logs.push((
                        "BOSS".into(),
                        srv.to_uppercase(),
                        format!("💀 Kill-feed: {} đã diệt {} → hủy dò M{} ngay", killer, boss_name, h.map_id),
                    ));
                    false
                } else {
                    true
                }
            });
            if before == self.hunts.len() {
                out.logs.push((
                    "INFO".into(),
                    srv.to_uppercase(),
                    format!("💀 {} đã diệt {}", killer, boss_name),
                ));
            }
            return out;
        }

        // Spawn notification!
        let (disp_gid, disp_glabel) = classify_radar_group(boss_name, map_id);
        let radar_id = self.next_id("rad");
        let resolved_map_name = if map_id >= 0 {
            map_name_static(map_id as u16).to_string()
        } else {
            map_name.to_string()
        };
        let matched = match_boss_spawn(boss_name, map_id, settings);

        self.push_radar(RadarEntry {
            id: radar_id.clone(),
            ts_ms: now_ms,
            server_id: srv.clone(),
            boss_name: boss_name.to_string(),
            group_id: matched.as_ref().map(|m| m.group_id.clone()).unwrap_or(disp_gid),
            group_label: matched.as_ref().map(|m| m.group_label.clone()).unwrap_or(disp_glabel),
            map_id,
            map_name: resolved_map_name.clone(),
            zone_id: zone_hint,
            status: if matched.is_some() { "sweeping".into() } else { "notified".into() },
            killer: String::new(),
            hp: 0,
            max_hp: 0,
            num_players: 0,
            max_players: 15,
            raw_msg: raw_msg.to_string(),
        });

        let Some(rule) = matched else {
            return out;
        };
        let mid = map_id as u16;

        // If `cmd=93` explicitly included zone hint -> jump straight into campaign!
        if zone_hint >= 0 && settings.auto_lock_on_find {
            let camp_id = self.open_campaign(
                &srv,
                &settings.operation_mode,
                false,
                &rule.group_id,
                &format!("{} · {}", boss_name, resolved_map_name),
                rule.target_names,
                rule.multi_phase,
                mid,
                zone_hint,
                settings.stop_hp_pct,
                &radar_id,
                now_ms,
            );
            out.logs.push((
                "BOSS".into(),
                srv.to_uppercase(),
                format!("🎯 [{}] {} xuất hiện M{} K{} → mở chiến dịch {}", rule.group_label, boss_name, mid, zone_hint, camp_id),
            ));
            return out;
        }

        // Skip duplicate hunt on same (server, map)
        if self.hunts.iter().any(|h| h.server_id == srv && h.map_id == mid)
            || self.campaigns.iter().any(|c| c.server_id == srv && c.map_id == mid && !c.manual)
        {
            return out;
        }

        let hunt_id = self.next_id("hunt");
        let zones = DEFAULT_SWEEP_ZONES
            .iter()
            .map(|&z| ZoneSlot {
                zone_id: z,
                state: ZoneScanState::Pending,
                assigned_to: None,
                assigned_ms: 0,
            })
            .collect();
        self.hunts.push(ActiveHunt {
            hunt_id: hunt_id.clone(),
            server_id: srv.clone(),
            boss_name: boss_name.to_string(),
            group_id: rule.group_id.clone(),
            group_label: rule.group_label.clone(),
            target_names: rule.target_names,
            multi_phase: rule.multi_phase,
            map_id: mid,
            started_ms: now_ms,
            ttl_sec: settings.hunt_ttl_sec,
            pass: 1,
            max_passes: settings.max_sweep_passes,
            zones,
            radar_id,
        });
        out.logs.push((
            "BOSS".into(),
            srv.to_uppercase(),
            format!("📡 [0ms Socket] {} tại M{} ({}) → chia khu quét song song ({})", boss_name, mid, resolved_map_name, hunt_id),
        ));
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_zone_scan_result(
        &mut self,
        hunt_id: &str,
        map_id: u16,
        zone_id: i8,
        status: &str,
        bosses: Vec<BossSighting>,
        num_players: i8,
        max_players: i8,
        settings: &AppSettings,
        now_ms: i64,
    ) -> ReconcileOutput {
        let mut out = ReconcileOutput::default();
        let Some(hidx) = self.hunts.iter().position(|h| h.hunt_id == hunt_id && h.map_id == map_id) else {
            return out;
        };

        if status == "found" && !bosses.is_empty() {
            let hunt = self.hunts.remove(hidx);
            let first = &bosses[0];
            let camp_mode = if settings.auto_lock_on_find {
                settings.operation_mode.as_str()
            } else {
                "radar"
            };
            let camp_id = self.open_campaign(
                &hunt.server_id,
                camp_mode,
                false,
                &hunt.group_id,
                &format!("{} · {}", first.name, map_name_static(map_id)),
                hunt.target_names,
                hunt.multi_phase,
                map_id,
                zone_id,
                settings.stop_hp_pct,
                &hunt.radar_id,
                now_ms,
            );
            if let Some(c) = self.campaigns.iter_mut().find(|c| c.camp_id == camp_id) {
                c.num_players = num_players;
                c.max_players = max_players.max(15);
                c.bosses = bosses.clone();
                c.last_boss_seen_ms = now_ms;
            }
            let rad_st = match camp_mode {
                "lock" => "locked",
                "fight" => "fighting",
                _ => "found",
            };
            self.update_radar_status(
                &hunt.radar_id,
                rad_st,
                Some(zone_id),
                Some((first.hp, first.max_hp)),
                Some((num_players, max_players.max(15))),
                None,
            );
            let msg = format!(
                "🎯 BẮT TRÚNG <b>{}</b> tại <b>{}</b> — M{} K{} ({}/{} người) · HP: {}",
                first.name,
                hunt.server_id.to_uppercase(),
                map_id,
                zone_id,
                num_players,
                max_players.max(15),
                first.hp
            );
            out.logs.push(("BOSS".into(), hunt.server_id.to_uppercase(), format!("🎯 Bắt trúng {} tại M{} K{} ({}/{}) → chế độ {}", first.name, map_id, zone_id, num_players, max_players.max(15), camp_mode)));
            out.telegram_alerts.push((format!("found:{}:{}:{}", hunt.server_id, map_id, zone_id), msg));
            return out;
        }

        let hunt = &mut self.hunts[hidx];
        if let Some(slot) = hunt.zones.iter_mut().find(|z| z.zone_id == zone_id) {
            slot.state = if status == "full" { ZoneScanState::Full } else { ZoneScanState::Empty };
            slot.assigned_to = None;
        }
        // Check if current pass completed
        let all_done = hunt.zones.iter().all(|z| matches!(z.state, ZoneScanState::Empty | ZoneScanState::Full));
        if all_done {
            if hunt.pass < hunt.max_passes {
                hunt.pass += 1;
                for z in &mut hunt.zones {
                    if z.state == ZoneScanState::Empty {
                        z.state = ZoneScanState::Pending;
                    }
                }
            } else {
                let finished = self.hunts.remove(hidx);
                self.update_radar_status(&finished.radar_id, "missed", None, None, None, None);
                out.logs.push((
                    "WARN".into(),
                    finished.server_id.to_uppercase(),
                    format!("⏹ Quét xong {}/{} vòng M{} không thấy {} (có thể đã chết/khu full) → đóng dò", finished.pass, finished.max_passes, finished.map_id, finished.boss_name),
                ));
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_boss_status(
        &mut self,
        acc_id: &str,
        camp_id: &str,
        map_id: u16,
        zone_id: i8,
        bosses: Vec<BossSighting>,
        num_players: i8,
        max_players: i8,
        vip_present: Vec<String>,
        settings: &AppSettings,
        now_ms: i64,
    ) {
        let Some(c) = self.campaigns.iter_mut().find(|c| c.camp_id == camp_id && c.map_id == map_id && c.zone_id == zone_id) else {
            return;
        };
        c.num_players = num_players;
        if max_players > 0 {
            c.max_players = max_players;
        }
        if !bosses.is_empty() {
            c.bosses = bosses.clone();
            c.last_boss_seen_ms = now_ms;
            c.phase_grace_until_ms = 0; // Boss alive / next phase spawned!
        }
        c.vip_present_by_acc.insert(acc_id.to_string(), vip_present);
        let mut union = HashSet::new();
        for list in c.vip_present_by_acc.values() {
            for name in list {
                union.insert(name.clone());
            }
        }
        c.vip_present = union;
        // Auto-cancel yield slot early the instant VIP enters!
        if c.yield_until_ms > now_ms && c.vip_present.len() >= settings.vip_reserve_slots.max(1) as usize {
            c.yield_until_ms = 0;
            c.yield_acc_id = None;
        }
        let radar_id = c.radar_id.clone();
        let first_hp = bosses.first().map(|b| (b.hp, b.max_hp));
        let mp = c.max_players;
        if !radar_id.is_empty() {
            let st = match c.mode.as_str() {
                "lock" => "locked",
                "fight" => "fighting",
                _ => "found",
            };
            self.update_radar_status(&radar_id, st, Some(zone_id), first_hp, Some((num_players, mp)), None);
        }
    }

    pub fn on_boss_cleared(
        &mut self,
        camp_id: &str,
        map_id: u16,
        zone_id: i8,
        settings: &AppSettings,
        now_ms: i64,
    ) -> ReconcileOutput {
        let mut out = ReconcileOutput::default();
        let Some(idx) = self.campaigns.iter().position(|c| c.camp_id == camp_id && c.map_id == map_id && c.zone_id == zone_id) else {
            return out;
        };
        if self.campaigns[idx].manual && self.campaigns[idx].target_names.is_empty() {
            return out; // Manual zone lock stays locked until user stops it!
        }
        if self.campaigns[idx].multi_phase && settings.phase_grace_sec > 0 {
            if self.campaigns[idx].phase_grace_until_ms == 0 {
                self.campaigns[idx].phase_grace_until_ms = now_ms + (settings.phase_grace_sec as i64) * 1000;
                self.campaigns[idx].bosses.clear();
                out.logs.push((
                    "BOSS".into(),
                    self.campaigns[idx].server_id.to_uppercase(),
                    format!("⏳ Boss M{} K{} vừa hạ — giữ khu {}s chờ nối pha tiếp theo...", map_id, zone_id, settings.phase_grace_sec),
                ));
            }
            return out;
        }
        let done = self.campaigns.remove(idx);
        if !done.radar_id.is_empty() {
            self.update_radar_status(&done.radar_id, "killed", Some(zone_id), Some((0, 0)), None, None);
        }
        out.logs.push((
            "BOSS".into(),
            done.server_id.to_uppercase(),
            format!("✅ Đã dọn xong {} tại M{} K{} → giải tán dàn về map chờ", done.label, map_id, zone_id),
        ));
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_manual_campaign(
        &mut self,
        server_id: &str,
        map_id: u16,
        zone_id: i8,
        mode: &str,
        label: &str,
        target_names: Vec<String>,
        stop_hp_pct: i32,
        now_ms: i64,
    ) -> String {
        let srv = server_id.to_ascii_lowercase();
        let lbl = if label.trim().is_empty() {
            format!("Kẹp tay · {} K{}", map_name_static(map_id), zone_id)
        } else {
            label.trim().to_string()
        };
        self.open_campaign(&srv, mode, true, "manual", &lbl, target_names, false, map_id, zone_id, stop_hp_pct, "", now_ms)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_campaign(
        &mut self,
        server_id: &str,
        mode: &str,
        manual: bool,
        group_id: &str,
        label: &str,
        target_names: Vec<String>,
        multi_phase: bool,
        map_id: u16,
        zone_id: i8,
        stop_hp_pct: i32,
        radar_id: &str,
        now_ms: i64,
    ) -> String {
        if let Some(ex) = self.campaigns.iter_mut().find(|c| {
            c.server_id.eq_ignore_ascii_case(server_id) && c.map_id == map_id && c.zone_id == zone_id
        }) {
            ex.mode = mode.to_string();
            ex.stop_hp_pct = stop_hp_pct;
            ex.phase_grace_until_ms = 0;
            return ex.camp_id.clone();
        }
        let camp_id = self.next_id("camp");
        self.campaigns.push(ActiveCampaign {
            camp_id: camp_id.clone(),
            server_id: server_id.to_ascii_lowercase(),
            mode: mode.to_string(),
            manual,
            group_id: group_id.to_string(),
            label: label.to_string(),
            target_names,
            multi_phase,
            map_id,
            zone_id,
            num_players: 0,
            max_players: 15,
            stop_hp_pct,
            started_ms: now_ms,
            inside_ids: Vec::new(),
            standby_ids: Vec::new(),
            yield_acc_id: None,
            yield_until_ms: 0,
            vip_present: HashSet::new(),
            vip_present_by_acc: HashMap::new(),
            bosses: Vec::new(),
            last_boss_seen_ms: now_ms,
            phase_grace_until_ms: 0,
            radar_id: radar_id.to_string(),
        });
        camp_id
    }

    pub fn yield_one_slot(&mut self, camp_id: &str, duration_secs: i64, now_ms: i64) -> Result<String, String> {
        let Some(c) = self.campaigns.iter_mut().find(|c| c.camp_id == camp_id) else {
            return Err("không tìm thấy chiến dịch".into());
        };
        let picked = c.inside_ids.last().cloned();
        c.yield_acc_id = picked.clone();
        c.yield_until_ms = now_ms + duration_secs.clamp(5, 60) * 1000;
        Ok(picked.unwrap_or_default())
    }

    pub fn switch_campaign_mode(&mut self, camp_id: &str, mode: &str, finish_now: bool) -> Result<(), String> {
        let Some(c) = self.campaigns.iter_mut().find(|c| c.camp_id == camp_id) else {
            return Err("không tìm thấy chiến dịch".into());
        };
        if matches!(mode, "lock" | "fight" | "radar") {
            c.mode = mode.to_string();
        }
        if finish_now {
            c.mode = "fight".into();
            c.stop_hp_pct = 0;
        }
        Ok(())
    }

    pub fn stop_campaign(&mut self, camp_id: &str) -> bool {
        let before = self.campaigns.len();
        self.campaigns.retain(|c| c.camp_id != camp_id);
        self.campaigns.len() < before
    }

    pub fn stop_hunt(&mut self, hunt_id: &str) -> bool {
        let before = self.hunts.len();
        self.hunts.retain(|h| h.hunt_id != hunt_id);
        self.hunts.len() < before
    }
}

pub fn make_custom_rule_template(name: &str, patterns: Vec<String>, map_ids: Vec<u16>, require_notify: bool, scan_interval_sec: u64, multi_phase: bool) -> CustomBossRule {
    CustomBossRule {
        id: crate::store::gen_id("cboss"),
        name: name.trim().to_string(),
        name_patterns: patterns,
        map_ids,
        require_notify,
        scan_interval_sec: scan_interval_sec.max(20),
        multi_phase,
        enabled: true,
    }
}
