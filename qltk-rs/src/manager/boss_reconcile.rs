//! Fleet reconciliation, periodic sweep triggering, and snapshot view building for `BossCoordinator`.

use std::collections::{HashMap, HashSet};

use nro_swarm::bot::boss_catalog::{find_preset, map_name_static};
use nro_swarm::bot::profile::BossDirective;

use crate::manager::boss_coord::{
    compute_target_inside, ActiveHunt, BossCoordinator, OnlineAccountInfo, ReconcileOutput,
    ZoneScanState, ZoneSlot, ASSIGN_TIMEOUT_MS, DEFAULT_SWEEP_ZONES,
};
use crate::model::{ActiveCampaignView, ActiveHuntView, AppSettings, CampMapSummary, RadarEntry};

impl BossCoordinator {
    /// Reconcile fleet assignments across all servers (called every 500ms and after every Boss event).
    pub fn reconcile(
        &mut self,
        online: &[OnlineAccountInfo],
        settings: &AppSettings,
        now_ms: i64,
    ) -> ReconcileOutput {
        let mut out = ReconcileOutput::default();

        // 1. Expire timed-out hunts (TTL hard cap) & expire phase_grace campaigns
        let mut expired_hunts = Vec::new();
        self.hunts.retain(|h| {
            let elapsed_sec = ((now_ms - h.started_ms).max(0) / 1000) as u64;
            if elapsed_sec >= h.ttl_sec {
                expired_hunts.push((h.radar_id.clone(), h.server_id.clone(), h.map_id, h.boss_name.clone()));
                false
            } else {
                true
            }
        });
        for (rad_id, srv, mid, bname) in expired_hunts {
            self.update_radar_status(&rad_id, "expired", None, None, None, None);
            out.logs.push(("WARN".into(), srv.to_uppercase(), format!("⏱ Hết hạn TTL dò {} ở M{} → về map chờ", bname, mid)));
        }

        let mut finished_grace = Vec::new();
        self.campaigns.retain(|c| {
            if c.phase_grace_until_ms > 0 && now_ms >= c.phase_grace_until_ms {
                finished_grace.push((c.radar_id.clone(), c.server_id.clone(), c.label.clone(), c.map_id, c.zone_id));
                false
            } else {
                true
            }
        });
        for (rad_id, srv, lbl, mid, zid) in finished_grace {
            if !rad_id.is_empty() {
                self.update_radar_status(&rad_id, "killed", Some(zid), Some((0, 0)), None, None);
            }
            out.logs.push(("BOSS".into(), srv.to_uppercase(), format!("✅ Hết chờ nối pha {} (M{} K{}) → giải tán khu", lbl, mid, zid)));
        }

        // 2. Spawn periodic active-watch hunts for non-notify bosses
        self.maybe_trigger_periodic_sweeps(online, settings, now_ms, &mut out);

        // 3. Group online accounts by server
        let mut by_server: HashMap<String, Vec<&OnlineAccountInfo>> = HashMap::new();
        for a in online {
            if a.in_world {
                by_server.entry(a.server_id.to_ascii_lowercase()).or_default().push(a);
            }
        }
        let mut assigned: HashSet<String> = HashSet::new();

        // 4. Scouts stand watch on wait_map_id ONLY when Pre-Camp is disabled;
        //    when Pre-Camp is enabled, scouts join the distinct-zone camp eyes in step 7!
        if !settings.camp_enabled || settings.camp_map_ids.is_empty() {
            for a in online {
                if a.role == "scout" {
                    assigned.insert(a.account_id.clone());
                    out.directives.insert(a.account_id.clone(), BossDirective::IdleWait { wait_map_id: settings.wait_map_id });
                    out.battle_roles.insert(a.account_id.clone(), "Canh Sóng".into());
                }
            }
        }

        // 5. Assign Active Campaigns (highest priority!)
        for camp in &mut self.campaigns {
            let Some(peers) = by_server.get(&camp.server_id) else {
                camp.inside_ids.clear();
                camp.standby_ids.clear();
                continue;
            };
            let online_set: HashSet<&str> = peers.iter().map(|p| p.account_id.as_str()).collect();
            camp.vip_present_by_acc.retain(|k, _| online_set.contains(k.as_str()));

            if camp.yield_until_ms > 0 && now_ms >= camp.yield_until_ms {
                camp.yield_until_ms = 0;
                camp.yield_acc_id = None;
            }
            let yield_active = camp.yield_until_ms > now_ms;

            for p in peers {
                if p.role == "vip" && !assigned.contains(&p.account_id) && !p.unreachable_maps.contains(&camp.map_id) {
                    assigned.insert(p.account_id.clone());
                    let dir = if camp.mode == "radar" {
                        BossDirective::LockZone {
                            camp_id: camp.camp_id.clone(),
                            map_id: camp.map_id,
                            zone_id: camp.zone_id,
                            target_names: camp.target_names.clone(),
                            keep_safe_corner: false,
                            use_shield: settings.use_shield,
                            eat_bean: settings.eat_bean,
                        }
                    } else {
                        BossDirective::FightBoss {
                            camp_id: camp.camp_id.clone(),
                            map_id: camp.map_id,
                            zone_id: camp.zone_id,
                            target_names: camp.target_names.clone(),
                            stop_hp_pct: 0,
                            auto_loot: settings.auto_loot_boss,
                            use_buffs: settings.use_buffs,
                        }
                    };
                    out.directives.insert(p.account_id.clone(), dir);
                    out.battle_roles.insert(p.account_id.clone(), format!("👑 VIP M{} K{}", camp.map_id, camp.zone_id));
                }
            }

            let mut eligible: Vec<&OnlineAccountInfo> = peers
                .iter()
                .copied()
                .filter(|p| {
                    p.role == "worker"
                        && !assigned.contains(&p.account_id)
                        && !p.unreachable_maps.contains(&camp.map_id)
                })
                .collect();

            let target_inside = compute_target_inside(
                &camp.mode,
                camp.max_players,
                camp.vip_present.len(),
                settings.vip_reserve_slots,
                yield_active,
            );

            let mut yielding_id: Option<String> = None;
            if yield_active {
                if let Some(ref yid) = camp.yield_acc_id {
                    if eligible.iter().any(|p| &p.account_id == yid) {
                        yielding_id = Some(yid.clone());
                    }
                }
                if yielding_id.is_none() {
                    if let Some(first_in) = camp.inside_ids.iter().find(|id| eligible.iter().any(|p| &p.account_id == *id)) {
                        yielding_id = Some(first_in.clone());
                        camp.yield_acc_id = yielding_id.clone();
                    }
                }
            }

            let prev_inside: HashSet<String> = camp.inside_ids.iter().cloned().collect();
            eligible.sort_by_key(|p| {
                let is_dead_rank = if p.is_die { 2 } else { 0 };
                let loc_rank = if !p.is_die && prev_inside.contains(&p.account_id) && p.map_id == camp.map_id as i32 && p.zone_id == camp.zone_id {
                    0
                } else if !p.is_die && p.map_id == camp.map_id as i32 {
                    1
                } else if !p.is_die && prev_inside.contains(&p.account_id) {
                    2
                } else {
                    3
                };
                (is_dead_rank, loc_rank, p.account_id.clone())
            });

            camp.inside_ids.clear();
            camp.standby_ids.clear();

            for p in eligible {
                assigned.insert(p.account_id.clone());
                if yielding_id.as_deref() == Some(p.account_id.as_str()) {
                    out.directives.insert(
                        p.account_id.clone(),
                        BossDirective::YieldSlot {
                            camp_id: camp.camp_id.clone(),
                            map_id: camp.map_id,
                            avoid_zone_id: camp.zone_id,
                            until_ms: camp.yield_until_ms,
                        },
                    );
                    out.battle_roles.insert(p.account_id.clone(), "🔓 Nhả Slot VIP".into());
                    continue;
                }
                if !p.is_die && camp.inside_ids.len() < target_inside {
                    camp.inside_ids.push(p.account_id.clone());
                    let dir = match camp.mode.as_str() {
                        "fight" => BossDirective::FightBoss {
                            camp_id: camp.camp_id.clone(),
                            map_id: camp.map_id,
                            zone_id: camp.zone_id,
                            target_names: camp.target_names.clone(),
                            stop_hp_pct: camp.stop_hp_pct,
                            auto_loot: settings.auto_loot_boss,
                            use_buffs: settings.use_buffs,
                        },
                        _ => BossDirective::LockZone {
                            camp_id: camp.camp_id.clone(),
                            map_id: camp.map_id,
                            zone_id: camp.zone_id,
                            target_names: camp.target_names.clone(),
                            keep_safe_corner: settings.keep_safe_corner,
                            use_shield: settings.use_shield,
                            eat_bean: settings.eat_bean,
                        },
                    };
                    let lbl = match camp.mode.as_str() {
                        "fight" => format!("⚔️ Đấm M{} K{}", camp.map_id, camp.zone_id),
                        "radar" => format!("📡 Soi M{} K{}", camp.map_id, camp.zone_id),
                        _ => format!("🔒 Kẹp M{} K{}", camp.map_id, camp.zone_id),
                    };
                    out.directives.insert(p.account_id.clone(), dir);
                    out.battle_roles.insert(p.account_id.clone(), lbl);
                } else {
                    camp.standby_ids.push(p.account_id.clone());
                    out.directives.insert(
                        p.account_id.clone(),
                        BossDirective::StandbyReserve {
                            camp_id: camp.camp_id.clone(),
                            map_id: camp.map_id,
                            avoid_zone_id: camp.zone_id,
                        },
                    );
                    out.battle_roles.insert(p.account_id.clone(), format!("🛡️ Dự Bị M{}", camp.map_id));
                }
            }
        }

        // 6. Assign Active Hunts (parallel zone sweep across remaining workers;
        //    workers already camping `hunt.map_id` get FIRST slices -> <1s cmd=21!)
        for hunt in &mut self.hunts {
            let Some(peers) = by_server.get(&hunt.server_id) else { continue };
            let mut workers: Vec<&OnlineAccountInfo> = peers
                .iter()
                .copied()
                .filter(|p| {
                    p.role == "worker"
                        && !assigned.contains(&p.account_id)
                        && !p.unreachable_maps.contains(&hunt.map_id)
                })
                .collect();
            if workers.is_empty() {
                continue;
            }
            workers.sort_by_key(|p| {
                let loc_rank = if p.map_id == hunt.map_id as i32 {
                    0u8
                } else if p.map_id >= 0 && settings.camp_map_ids.contains(&(p.map_id as u16)) {
                    1u8
                } else {
                    2u8
                };
                (loc_rank, p.account_id.clone())
            });
            let worker_set: HashSet<&str> = workers.iter().map(|w| w.account_id.as_str()).collect();
            for z in &mut hunt.zones {
                if z.state == ZoneScanState::Assigned {
                    let dead = z.assigned_to.as_deref().map(|id| !worker_set.contains(id)).unwrap_or(true);
                    if dead || now_ms - z.assigned_ms > ASSIGN_TIMEOUT_MS {
                        z.state = ZoneScanState::Pending;
                        z.assigned_to = None;
                    }
                }
            }
            let pending_indices: Vec<usize> = hunt
                .zones
                .iter()
                .enumerate()
                .filter(|(_, z)| z.state == ZoneScanState::Pending)
                .map(|(i, _)| i)
                .collect();
            let mut per_worker: HashMap<String, Vec<i8>> = HashMap::new();
            for z in &hunt.zones {
                if z.state == ZoneScanState::Assigned {
                    if let Some(ref aid) = z.assigned_to {
                        per_worker.entry(aid.clone()).or_default().push(z.zone_id);
                    }
                }
            }
            for (k, zidx) in pending_indices.into_iter().enumerate() {
                let w = workers[k % workers.len()];
                hunt.zones[zidx].state = ZoneScanState::Assigned;
                hunt.zones[zidx].assigned_to = Some(w.account_id.clone());
                hunt.zones[zidx].assigned_ms = now_ms;
                per_worker.entry(w.account_id.clone()).or_default().push(hunt.zones[zidx].zone_id);
            }
            for w in workers {
                if let Some(mut zlist) = per_worker.remove(&w.account_id) {
                    if !zlist.is_empty() {
                        zlist.sort_unstable();
                        assigned.insert(w.account_id.clone());
                        let label = format!("🔍 Quét M{} ({} khu)", hunt.map_id, zlist.len());
                        out.directives.insert(
                            w.account_id.clone(),
                            BossDirective::SweepZones {
                                hunt_id: hunt.hunt_id.clone(),
                                map_id: hunt.map_id,
                                zones: zlist,
                                target_names: hunt.target_names.clone(),
                                group_id: hunt.group_id.clone(),
                            },
                        );
                        out.battle_roles.insert(w.account_id.clone(), label);
                    }
                }
            }
        }

        // 7. Pre-Camp distinct-zone distribution for remaining idle workers/scouts
        self.assign_pre_camp_workers(online, &mut assigned, settings, &mut out);

        // 8. Everyone else -> IdleWait
        for a in online {
            if !assigned.contains(&a.account_id) {
                out.directives.insert(
                    a.account_id.clone(),
                    BossDirective::IdleWait { wait_map_id: settings.wait_map_id },
                );
                out.battle_roles.insert(a.account_id.clone(), "Chờ Sóng".into());
            }
        }
        out
    }

    fn maybe_trigger_periodic_sweeps(
        &mut self,
        online: &[OnlineAccountInfo],
        settings: &AppSettings,
        now_ms: i64,
        out: &mut ReconcileOutput,
    ) {
        let servers: HashSet<String> = online
            .iter()
            .filter(|a| a.in_world && a.role == "worker")
            .map(|a| a.server_id.to_ascii_lowercase())
            .collect();
        if servers.is_empty() {
            return;
        }
        let mut rules: Vec<(String, String, Vec<String>, Vec<u16>, u64, bool)> = Vec::new();
        for cr in &settings.custom_bosses {
            if cr.enabled && !cr.require_notify && !cr.map_ids.is_empty() {
                rules.push((cr.id.clone(), cr.name.clone(), cr.name_patterns.clone(), cr.map_ids.clone(), cr.scan_interval_sec.max(20), cr.multi_phase));
            }
        }
        if !settings.only_notify_bosses && settings.active_watch_enabled {
            for pid in &settings.enabled_presets {
                if let Some(p) = find_preset(pid) {
                    if !p.allowed_maps.is_empty() {
                        rules.push((
                            p.id.to_string(),
                            p.label.to_string(),
                            p.name_patterns.iter().map(|s| (*s).to_string()).collect(),
                            p.allowed_maps.to_vec(),
                            settings.active_watch_interval_sec.max(20),
                            p.multi_phase,
                        ));
                    }
                }
            }
        }
        for srv in servers {
            if self.hunts.iter().any(|h| h.server_id == srv) || self.campaigns.iter().any(|c| c.server_id == srv) {
                continue;
            }
            for (rid, label, patterns, maps, interval_sec, multi_phase) in &rules {
                let key = format!("{}|{}", srv, rid);
                let next_at = self.custom_next_scan_ms.get(&key).copied().unwrap_or(0);
                if now_ms < next_at {
                    continue;
                }
                let mid = maps[0];
                self.custom_next_scan_ms.insert(key, now_ms + (*interval_sec as i64) * 1000);
                let hunt_id = self.next_id("hunt");
                let zones = DEFAULT_SWEEP_ZONES
                    .iter()
                    .map(|&z| ZoneSlot { zone_id: z, state: ZoneScanState::Pending, assigned_to: None, assigned_ms: 0 })
                    .collect();
                self.hunts.push(ActiveHunt {
                    hunt_id: hunt_id.clone(),
                    server_id: srv.clone(),
                    boss_name: label.clone(),
                    group_id: rid.clone(),
                    group_label: label.clone(),
                    target_names: patterns.clone(),
                    multi_phase: *multi_phase,
                    map_id: mid,
                    started_ms: now_ms,
                    ttl_sec: settings.hunt_ttl_sec,
                    pass: 1,
                    max_passes: 1,
                    zones,
                    radar_id: String::new(),
                });
                out.logs.push(("INFO".into(), srv.to_uppercase(), format!("🔄 Quét chủ động {} tại M{} (chu kỳ {}s)", label, mid, interval_sec)));
                break;
            }
        }
    }

    pub fn build_views(&self, settings: &AppSettings, now_ms: i64) -> (Vec<ActiveHuntView>, Vec<ActiveCampaignView>, Vec<CampMapSummary>, Vec<RadarEntry>) {
        let hunts = self
            .hunts
            .iter()
            .map(|h| {
                let empty = h.zones.iter().filter(|z| z.state == ZoneScanState::Empty).count();
                let full = h.zones.iter().filter(|z| z.state == ZoneScanState::Full).count();
                let assg = h.zones.iter().filter(|z| z.state == ZoneScanState::Assigned).count();
                let workers: HashSet<&str> = h.zones.iter().filter_map(|z| z.assigned_to.as_deref()).collect();
                ActiveHuntView {
                    hunt_id: h.hunt_id.clone(),
                    server_id: h.server_id.clone(),
                    boss_name: h.boss_name.clone(),
                    group_id: h.group_id.clone(),
                    group_label: h.group_label.clone(),
                    map_id: h.map_id,
                    map_name: map_name_static(h.map_id).to_string(),
                    started_ms: h.started_ms,
                    ttl_sec: h.ttl_sec,
                    elapsed_sec: ((now_ms - h.started_ms).max(0) / 1000) as u64,
                    pass: h.pass,
                    max_passes: h.max_passes,
                    zones_total: h.zones.len(),
                    zones_empty: empty,
                    zones_full: full,
                    zones_assigned: assg,
                    workers_count: workers.len(),
                }
            })
            .collect();

        let campaigns = self
            .campaigns
            .iter()
            .map(|c| {
                let yield_rem = if c.yield_until_ms > now_ms { (c.yield_until_ms - now_ms + 999) / 1000 } else { 0 };
                let grace_rem = if c.phase_grace_until_ms > now_ms { (c.phase_grace_until_ms - now_ms + 999) / 1000 } else { 0 };
                let mut vips: Vec<String> = c.vip_present.iter().cloned().collect();
                vips.sort();
                let target_in = compute_target_inside(
                    &c.mode,
                    c.max_players,
                    c.vip_present.len(),
                    settings.vip_reserve_slots,
                    yield_rem > 0,
                );
                ActiveCampaignView {
                    camp_id: c.camp_id.clone(),
                    server_id: c.server_id.clone(),
                    mode: c.mode.clone(),
                    manual: c.manual,
                    group_id: c.group_id.clone(),
                    label: c.label.clone(),
                    map_id: c.map_id,
                    map_name: map_name_static(c.map_id).to_string(),
                    zone_id: c.zone_id,
                    num_players: c.num_players,
                    max_players: c.max_players,
                    target_inside: target_in,
                    inside_count: c.inside_ids.len(),
                    standby_count: c.standby_ids.len(),
                    yielding_count: if yield_rem > 0 && c.yield_acc_id.is_some() { 1 } else { 0 },
                    vip_present: vips,
                    vip_reserve_slots: settings.vip_reserve_slots,
                    yield_remaining_sec: yield_rem,
                    phase_grace_remaining_sec: grace_rem,
                    stop_hp_pct: c.stop_hp_pct,
                    bosses: c.bosses.clone(),
                    started_ms: c.started_ms,
                }
            })
            .collect();

        (hunts, campaigns, self.camp_summary.clone(), self.radar.iter().cloned().collect())
    }
}
