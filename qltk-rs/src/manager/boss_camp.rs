//! Pre-Camp distribution across selected maps with strictly distinct zones per account,
//! plus 0ms visual Boss spotting (`CampBossSpotted`) that bypasses `cmd=93` lag and blind sweeps.

use std::collections::{HashMap, HashSet};

use nro_swarm::bot::boss_catalog::{find_preset, map_name_static};
use nro_swarm::bot::profile::{BossDirective, BossSighting};

use crate::manager::boss_coord::{
    classify_radar_group, match_boss_spawn, BossCoordinator, OnlineAccountInfo, ReconcileOutput,
};
use crate::model::{AppSettings, CampMapSummary, RadarEntry};

const MAX_CAMP_ZONES: i8 = 20;

/// SSOT: Boss name patterns to watch while Pre-Camping `map_id`.
/// Empty result means watch ANY real hostile Boss on that map.
pub(crate) fn camp_target_names_for_map(map_id: u16, settings: &AppSettings) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for pid in &settings.enabled_presets {
        let Some(p) = find_preset(pid) else { continue };
        if !p.allowed_maps.is_empty() && !p.allowed_maps.contains(&map_id) {
            continue;
        }
        for pat in p.name_patterns {
            if seen.insert((*pat).to_string()) {
                out.push((*pat).to_string());
            }
        }
    }
    for rule in &settings.custom_bosses {
        if !rule.enabled {
            continue;
        }
        if !rule.map_ids.is_empty() && !rule.map_ids.contains(&map_id) {
            continue;
        }
        for pat in &rule.name_patterns {
            let trimmed = pat.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

impl BossCoordinator {
    /// Distribute unassigned workers & scouts evenly across `settings.camp_map_ids`,
    /// enforcing strictly distinct zones (`K0, K1, K2...`) per `(server_id, map_id)`.
    pub(crate) fn assign_pre_camp_workers(
        &mut self,
        online: &[OnlineAccountInfo],
        assigned: &mut HashSet<String>,
        settings: &AppSettings,
        out: &mut ReconcileOutput,
    ) {
        self.camp_summary.clear();
        if !settings.camp_enabled || settings.camp_map_ids.is_empty() {
            return;
        }

        let camp_maps: &[u16] = &settings.camp_map_ids;
        let mut by_server: HashMap<String, Vec<&OnlineAccountInfo>> = HashMap::new();
        for a in online {
            if a.in_world
                && !assigned.contains(&a.account_id)
                && matches!(a.role.as_str(), "worker" | "scout")
            {
                by_server
                    .entry(a.server_id.to_ascii_lowercase())
                    .or_default()
                    .push(a);
            }
        }

        let mut servers: Vec<String> = by_server.keys().cloned().collect();
        servers.sort();

        for srv in servers {
            let mut peers = by_server.remove(&srv).unwrap_or_default();
            if peers.is_empty() {
                continue;
            }
            peers.sort_by(|a, b| a.account_id.cmp(&b.account_id));

            let n = peers.len();
            let m = camp_maps.len();
            let base = n / m;
            let mut extra_left = n % m;

            let mut buckets: HashMap<u16, Vec<&OnlineAccountInfo>> =
                camp_maps.iter().map(|&mid| (mid, Vec::new())).collect();
            let mut placed: HashSet<String> = HashSet::new();

            // Pass 1 (Sticky): keep accounts already standing on a camp map without starving empty maps
            for &p in &peers {
                if p.map_id < 0 {
                    continue;
                }
                let mid = p.map_id as u16;
                if !camp_maps.contains(&mid) || p.unreachable_maps.contains(&mid) {
                    continue;
                }
                let cur_len = buckets.get(&mid).map(|v| v.len()).unwrap_or(0);
                if cur_len < base {
                    buckets.get_mut(&mid).unwrap().push(p);
                    placed.insert(p.account_id.clone());
                } else if cur_len == base && extra_left > 0 {
                    buckets.get_mut(&mid).unwrap().push(p);
                    placed.insert(p.account_id.clone());
                    extra_left -= 1;
                }
            }

            // Pass 2 (Balanced fill): assign remaining accounts to the smallest eligible camp map
            for &p in &peers {
                if placed.contains(&p.account_id) {
                    continue;
                }
                let best_mid = camp_maps
                    .iter()
                    .copied()
                    .filter(|mid| !p.unreachable_maps.contains(mid))
                    .min_by_key(|mid| {
                        let len = buckets.get(mid).map(|v| v.len()).unwrap_or(0);
                        (len, *mid)
                    });
                if let Some(mid) = best_mid {
                    buckets.get_mut(&mid).unwrap().push(p);
                    placed.insert(p.account_id.clone());
                }
            }

            // Pass 3 (Distinct zone splitting per map)
            for &mid in camp_maps {
                let Some(mut group) = buckets.remove(&mid) else { continue };
                if group.is_empty() {
                    continue;
                }
                // Accounts already on `mid` with a valid zone get priority to keep their current zone (0 wasted hops!)
                group.sort_by_key(|p| {
                    let on_map_rank = if p.map_id == mid as i32 && p.zone_id >= 0 && p.zone_id < MAX_CAMP_ZONES {
                        0u8
                    } else {
                        1u8
                    };
                    (on_map_rank, p.account_id.clone())
                });

                let mut claimed_zones: HashSet<i8> = HashSet::new();
                let mut assignments: Vec<(&OnlineAccountInfo, i8)> = Vec::with_capacity(group.len());

                // 3a: Keep unique current zones first
                let mut need_zone: Vec<&OnlineAccountInfo> = Vec::new();
                for p in group {
                    if p.map_id == mid as i32
                        && p.zone_id >= 0
                        && p.zone_id < MAX_CAMP_ZONES
                        && claimed_zones.insert(p.zone_id)
                    {
                        assignments.push((p, p.zone_id));
                    } else {
                        need_zone.push(p);
                    }
                }

                // 3b: Assign lowest unclaimed zone 0..20 to the rest
                for (idx, p) in need_zone.into_iter().enumerate() {
                    let z = (0..MAX_CAMP_ZONES)
                        .find(|cand| !claimed_zones.contains(cand))
                        .unwrap_or((idx as i8) % MAX_CAMP_ZONES);
                    claimed_zones.insert(z);
                    assignments.push((p, z));
                }

                let target_names = camp_target_names_for_map(mid, settings);
                let mut summary_zones: Vec<i8> = assignments.iter().map(|(_, z)| *z).collect();
                summary_zones.sort_unstable();
                summary_zones.dedup();

                for (p, z) in &assignments {
                    let mut avoid: Vec<i8> = claimed_zones
                        .iter()
                        .copied()
                        .filter(|&cz| cz != *z)
                        .collect();
                    avoid.sort_unstable();
                    assigned.insert(p.account_id.clone());
                    out.directives.insert(
                        p.account_id.clone(),
                        BossDirective::CampZone {
                            map_id: mid,
                            zone_id: *z,
                            avoid_zones: avoid,
                            target_names: target_names.clone(),
                            keep_safe_corner: settings.keep_safe_corner,
                            use_shield: settings.use_shield,
                            eat_bean: settings.eat_bean,
                        },
                    );
                    out.battle_roles.insert(
                        p.account_id.clone(),
                        format!("🏕️ Camp M{} K{}", mid, z),
                    );
                }

                self.camp_summary.push(CampMapSummary {
                    server_id: srv.clone(),
                    map_id: mid,
                    map_name: map_name_static(mid).to_string(),
                    accounts_count: assignments.len(),
                    zones: summary_zones,
                });
            }
        }
    }

    /// 0ms direct visual spot from a camping account (skips `cmd=93` lag & blind sweep!).
    #[allow(clippy::too_many_arguments)]
    pub fn on_camp_boss_spotted(
        &mut self,
        server_id: &str,
        map_id: u16,
        zone_id: i8,
        bosses: Vec<BossSighting>,
        num_players: i8,
        max_players: i8,
        settings: &AppSettings,
        now_ms: i64,
    ) -> ReconcileOutput {
        let mut out = ReconcileOutput::default();
        if bosses.is_empty() || zone_id < 0 {
            return out;
        }
        let srv = server_id.to_ascii_lowercase();

        // Already running a campaign for this exact (server, map, zone) -> just refresh telemetry
        if let Some(ex) = self.campaigns.iter_mut().find(|c| {
            c.server_id.eq_ignore_ascii_case(&srv) && c.map_id == map_id && c.zone_id == zone_id
        }) {
            ex.bosses = bosses;
            ex.num_players = num_players;
            if max_players > 0 {
                ex.max_players = max_players;
            }
            ex.last_boss_seen_ms = now_ms;
            ex.phase_grace_until_ms = 0;
            return out;
        }

        let first = &bosses[0];
        let matched = match_boss_spawn(&first.name, map_id as i32, settings);
        let (group_id, group_label, target_names, multi_phase) = if let Some(rule) = matched {
            (rule.group_id, rule.group_label, rule.target_names, rule.multi_phase)
        } else {
            let (gid, glbl) = classify_radar_group(&first.name, map_id as i32);
            let mut pats = camp_target_names_for_map(map_id, settings);
            if pats.is_empty() {
                pats.push(first.name.clone());
            }
            (gid, glbl, pats, false)
        };

        // Close any active blind sweep on `(srv, map_id)` since we already found the exact zone!
        let mut radar_id = String::new();
        if let Some(hidx) = self.hunts.iter().position(|h| h.server_id == srv && h.map_id == map_id) {
            let hunt = self.hunts.remove(hidx);
            radar_id = hunt.radar_id;
        }

        let camp_mode = if settings.auto_lock_on_find {
            settings.operation_mode.as_str()
        } else {
            "radar"
        };
        let rad_st = match camp_mode {
            "lock" => "locked",
            "fight" => "fighting",
            _ => "found",
        };
        let mname = map_name_static(map_id).to_string();

        if radar_id.is_empty() {
            radar_id = self.next_id("rad");
            self.push_radar(RadarEntry {
                id: radar_id.clone(),
                ts_ms: now_ms,
                server_id: srv.clone(),
                boss_name: first.name.clone(),
                group_id: group_id.clone(),
                group_label: group_label.clone(),
                map_id: map_id as i32,
                map_name: mname.clone(),
                zone_id,
                status: rad_st.into(),
                killer: String::new(),
                hp: first.hp,
                max_hp: first.max_hp,
                num_players,
                max_players: max_players.max(15),
                raw_msg: format!("[CAMP 0ms] {} xuất hiện trực tiếp tại M{} K{}", first.name, map_id, zone_id),
            });
        } else {
            self.update_radar_status(
                &radar_id,
                rad_st,
                Some(zone_id),
                Some((first.hp, first.max_hp)),
                Some((num_players, max_players.max(15))),
                None,
            );
        }

        let camp_id = self.open_campaign(
            &srv,
            camp_mode,
            false,
            &group_id,
            &format!("{} · {}", first.name, mname),
            target_names,
            multi_phase,
            map_id,
            zone_id,
            settings.stop_hp_pct,
            &radar_id,
            now_ms,
        );
        if let Some(c) = self.campaigns.iter_mut().find(|c| c.camp_id == camp_id) {
            c.num_players = num_players;
            c.max_players = max_players.max(15);
            c.bosses = bosses.clone();
            c.last_boss_seen_ms = now_ms;
        }

        out.logs.push((
            "BOSS".into(),
            srv.to_uppercase(),
            format!(
                "🏕️ [CAMP 0ms] Bắt sống {} tại M{} K{} ({}/{}) → dồn dàn ({})",
                first.name,
                map_id,
                zone_id,
                num_players,
                max_players.max(15),
                camp_mode
            ),
        ));
        out.telegram_alerts.push((
            format!("camp_found:{}:{}:{}", srv, map_id, zone_id),
            format!(
                "🏕️ <b>[CAMP 0ms]</b> Phát hiện <b>{}</b> tại <b>{}</b> — M{} K{} ({}/{} người) · HP: {}",
                first.name,
                srv.to_uppercase(),
                map_id,
                zone_id,
                num_players,
                max_players.max(15),
                first.hp
            ),
        ));
        out
    }
}
