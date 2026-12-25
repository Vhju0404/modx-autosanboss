//! Execution modes for `BotFsm`: `SweepZones`, `LockZone`, `StandbyReserve`/`YieldSlot`, and `FightBoss`.

use std::sync::Arc;

use crate::bot::boss_combat::{
    collect_matching_bosses, compute_safe_corner, effective_skill_range, find_best_boss,
    pick_boss_attack_skill, should_hold_fire_for_lasthit, step_move_to, try_eat_bean,
    try_loot_boss_drops, try_survival_buffs,
};
use crate::bot::boss_fsm::{
    BotFsm, BOSS_STATUS_INTERVAL_MS, CLEARED_EMIT_COOLDOWN_MS, LOOT_WINDOW_AFTER_KILL_MS,
    NO_BOSS_CONFIRM_MS, SWEEP_INSPECT_MS, ZONE_POPULATE_GRACE_MS,
};
use crate::bot::profile::{BossOutboundEvent, BossSighting};
use crate::proto::codec::Packet;
use crate::proto::tx;
use crate::state::SessionState;
use crate::text::fold_vi;
use crate::world::graph::MapGraph;
use crate::world::shared::{is_offline_map, SharedWorld};

impl BotFsm {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick_sweep(
        &mut self,
        st: &mut SessionState,
        world: &Arc<SharedWorld>,
        graph: &Arc<MapGraph>,
        hunt_id: &str,
        map_id: u16,
        zones: &[i8],
        target_names: &[String],
        _group_id: &str,
        now_ms: i64,
        out_pkts: &mut Vec<Packet>,
    ) {
        if self.sweep_reported_found {
            self.set_state("SweepFound", &format!("Đã bắt Boss M{} K{} — chờ lệnh khóa", st.map_id, st.zone_id));
            return;
        }
        if !self.ensure_on_map(st, world, graph, map_id, now_ms, out_pkts) {
            return;
        }
        if is_offline_map(map_id) {
            return;
        }
        let found_here = collect_matching_bosses(st, target_names);
        if !found_here.is_empty() {
            let (np, mp) = current_zone_counts(st);
            self.sweep_reported_found = true;
            self.outbound.push(BossOutboundEvent::ZoneScanResult {
                hunt_id: hunt_id.to_string(),
                map_id,
                zone_id: st.zone_id,
                status: "found".into(),
                bosses: found_here,
                num_players: np,
                max_players: mp,
            });
            self.set_state("SweepFound", &format!("🎯 Bắt trúng Boss tại M{} K{}!", map_id, st.zone_id));
            return;
        }

        if st.zones_updated_ms == 0 || now_ms - st.zones_updated_ms > 6_000 {
            if self.sweep_last_zone_list_ms == 0 || now_ms - self.sweep_last_zone_list_ms >= 2_000 {
                self.sweep_last_zone_list_ms = now_ms;
                out_pkts.push(tx::open_ui_zone());
            }
        }
        if self.sweep_idx >= zones.len() {
            self.set_state("SweepDone", &format!("Quét xong dải khu M{}", map_id));
            return;
        }
        let target_z = zones[self.sweep_idx];

        if st.zone_id != target_z {
            if let Some(ze) = st.zones.iter().find(|z| z.zone_id == target_z) {
                if ze.max_players > 0 && ze.num_players >= ze.max_players {
                    self.outbound.push(BossOutboundEvent::ZoneScanResult {
                        hunt_id: hunt_id.to_string(),
                        map_id,
                        zone_id: target_z,
                        status: "full".into(),
                        bosses: Vec::new(),
                        num_players: ze.num_players,
                        max_players: ze.max_players,
                    });
                    self.sweep_idx += 1;
                    self.sweep_last_req_ms = 0;
                    return;
                }
            }
            if self.sweep_last_req_ms == 0 || now_ms - self.sweep_last_req_ms >= 1_800 {
                self.sweep_last_req_ms = now_ms;
                out_pkts.push(tx::request_change_zone(target_z));
            }
            self.set_state("SweepMove", &format!("🔍 Dò M{} → K{} ({}/{})", map_id, target_z, self.sweep_idx + 1, zones.len()));
            return;
        }

        if self.sweep_zone_entered_ms == 0 {
            self.sweep_zone_entered_ms = now_ms;
        }
        if now_ms - self.sweep_zone_entered_ms < SWEEP_INSPECT_MS {
            self.set_state("SweepInspect", &format!("🔍 Soi M{} K{}...", map_id, target_z));
            return;
        }
        let (np, mp) = current_zone_counts(st);
        self.outbound.push(BossOutboundEvent::ZoneScanResult {
            hunt_id: hunt_id.to_string(),
            map_id,
            zone_id: target_z,
            status: "empty".into(),
            bosses: Vec::new(),
            num_players: np,
            max_players: mp,
        });
        self.sweep_idx += 1;
        self.sweep_zone_entered_ms = 0;
        self.sweep_last_req_ms = 0;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick_lock_zone(
        &mut self,
        st: &mut SessionState,
        world: &Arc<SharedWorld>,
        graph: &Arc<MapGraph>,
        camp_id: &str,
        map_id: u16,
        zone_id: i8,
        target_names: &[String],
        keep_safe_corner: bool,
        use_shield: bool,
        eat_bean: bool,
        now_ms: i64,
        out_pkts: &mut Vec<Packet>,
    ) {
        if !self.ensure_on_map(st, world, graph, map_id, now_ms, out_pkts) {
            return;
        }
        if !is_offline_map(map_id) && st.zone_id != zone_id {
            self.entered_target_zone_ms = 0;
            self.no_boss_since_ms = 0;
            if self.last_zone_req_ms == 0 || now_ms - self.last_zone_req_ms >= 1_800 {
                self.last_zone_req_ms = now_ms;
                out_pkts.push(tx::request_change_zone(zone_id));
            }
            self.set_state("LockEnter", &format!("🔒 Vào M{} K{} kẹp khu...", map_id, zone_id));
            return;
        }

        if self.entered_target_zone_ms == 0 {
            self.entered_target_zone_ms = now_ms;
        }
        if self.last_zone_list_req_ms == 0 || now_ms - self.last_zone_list_req_ms >= 5_000 {
            self.last_zone_list_req_ms = now_ms;
            out_pkts.push(tx::open_ui_zone());
        }
        if eat_bean {
            let _ = try_eat_bean(
                st,
                world,
                self.profile.eat_bean_hp_pct,
                self.profile.eat_bean_mp_pct,
                &mut self.last_bean_ms,
                now_ms,
                out_pkts,
            );
        }
        if use_shield {
            let _ = try_survival_buffs(st, world, true, &[], &mut self.last_buff_ms, now_ms, out_pkts);
        }
        if keep_safe_corner {
            let (sx, sy) = compute_safe_corner(st, target_names);
            let _ = step_move_to(st, &mut self.last_move_ms, sx, sy, false, now_ms, out_pkts);
        }

        let bosses = collect_matching_bosses(st, target_names);
        self.emit_boss_status_periodic(st, camp_id, map_id, zone_id, &bosses, now_ms);
        self.check_and_emit_boss_cleared(camp_id, map_id, zone_id, !bosses.is_empty(), !target_names.is_empty(), now_ms);

        let (np, mp) = current_zone_counts(st);
        let boss_lbl = bosses
            .first()
            .map(|b| format!("{} ({} HP)", b.name, b.hp))
            .unwrap_or_else(|| "Đang giữ khu".into());
        self.set_state("LockZone", &format!("🔒 Kẹp M{} K{} ({}/{}) · {}", map_id, zone_id, np, mp, boss_lbl));
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick_standby_or_yield(
        &mut self,
        st: &mut SessionState,
        world: &Arc<SharedWorld>,
        graph: &Arc<MapGraph>,
        _camp_id: &str,
        map_id: u16,
        avoid_zone_id: i8,
        is_yield: bool,
        now_ms: i64,
        out_pkts: &mut Vec<Packet>,
    ) {
        if !self.ensure_on_map(st, world, graph, map_id, now_ms, out_pkts) {
            return;
        }
        if !is_offline_map(map_id) && st.zone_id == avoid_zone_id {
            if st.zones_updated_ms == 0 || now_ms - st.zones_updated_ms > 5_000 {
                if self.last_zone_list_req_ms == 0 || now_ms - self.last_zone_list_req_ms >= 1_500 {
                    self.last_zone_list_req_ms = now_ms;
                    out_pkts.push(tx::open_ui_zone());
                }
            }
            let alt = pick_adjacent_zone(st, avoid_zone_id);
            if self.last_zone_req_ms == 0 || now_ms - self.last_zone_req_ms >= 1_600 {
                self.last_zone_req_ms = now_ms;
                out_pkts.push(tx::request_change_zone(alt));
            }
            let lbl = if is_yield { "🔓 Nhả slot → K" } else { "🛡️ Dự bị → K" };
            self.set_state(if is_yield { "YieldSlot" } else { "StandbyReserve" }, &format!("{}{}", lbl, alt));
            return;
        }
        if is_yield {
            self.set_state("YieldSlot", &format!("🔓 Đã nhả slot K{} (đứng M{} K{})", avoid_zone_id, st.map_id, st.zone_id));
        } else {
            self.set_state("StandbyReserve", &format!("🛡️ Dự bị vòng ngoài M{} K{} (trực trám K{})", st.map_id, st.zone_id, avoid_zone_id));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick_fight_boss(
        &mut self,
        st: &mut SessionState,
        world: &Arc<SharedWorld>,
        graph: &Arc<MapGraph>,
        camp_id: &str,
        map_id: u16,
        zone_id: i8,
        target_names: &[String],
        stop_hp_pct: i32,
        auto_loot: bool,
        use_buffs: bool,
        now_ms: i64,
        out_pkts: &mut Vec<Packet>,
    ) {
        if !self.ensure_on_map(st, world, graph, map_id, now_ms, out_pkts) {
            return;
        }
        if !is_offline_map(map_id) && st.zone_id != zone_id {
            self.entered_target_zone_ms = 0;
            self.no_boss_since_ms = 0;
            if self.last_zone_req_ms == 0 || now_ms - self.last_zone_req_ms >= 1_800 {
                self.last_zone_req_ms = now_ms;
                out_pkts.push(tx::request_change_zone(zone_id));
            }
            self.set_state("FightEnter", &format!("⚔️ Vào M{} K{} đấm Boss...", map_id, zone_id));
            return;
        }

        if self.entered_target_zone_ms == 0 {
            self.entered_target_zone_ms = now_ms;
        }
        if self.last_zone_list_req_ms == 0 || now_ms - self.last_zone_list_req_ms >= 5_000 {
            self.last_zone_list_req_ms = now_ms;
            out_pkts.push(tx::open_ui_zone());
        }
        if use_buffs {
            if let Some(buff_lbl) = try_survival_buffs(
                st,
                world,
                false,
                &self.profile.attack_skill_ids,
                &mut self.last_buff_ms,
                now_ms,
                out_pkts,
            ) {
                self.set_state("FightBuff", &format!("⚔️ Buff {}", buff_lbl));
                return;
            }
        }

        let bosses = collect_matching_bosses(st, target_names);
        self.emit_boss_status_periodic(st, camp_id, map_id, zone_id, &bosses, now_ms);

        let Some(boss) = find_best_boss(st, target_names).cloned() else {
            if auto_loot && self.last_boss_seen_ms > 0 && now_ms - self.last_boss_seen_ms <= LOOT_WINDOW_AFTER_KILL_MS {
                if let Some(msg) = try_loot_boss_drops(st, &mut self.last_move_ms, &mut self.last_pick_ms, now_ms, out_pkts) {
                    self.set_state("BossLoot", &msg);
                    return;
                }
            }
            self.check_and_emit_boss_cleared(camp_id, map_id, zone_id, false, true, now_ms);
            self.set_state("FightScan", &format!("⚔️ Chờ Boss M{} K{}...", map_id, zone_id));
            return;
        };

        self.last_boss_seen_ms = now_ms;
        self.no_boss_since_ms = 0;

        if should_hold_fire_for_lasthit(boss.hp, boss.max_hp, stop_hp_pct, &self.profile.role) {
            let (sx, sy) = compute_safe_corner(st, target_names);
            let _ = step_move_to(st, &mut self.last_move_ms, sx, sy, false, now_ms, out_pkts);
            let pct = if boss.max_hp > 0 { (boss.hp * 100) / boss.max_hp } else { 0 };
            self.set_state("HoldLastHit", &format!("⏸ Nhường Last-Hit {} ({}% HP)", boss.name, pct));
            return;
        }

        let sk_opt = pick_boss_attack_skill(st, &self.profile, world, now_ms);
        let (rx, ry) = sk_opt.as_ref().map(effective_skill_range).unwrap_or((48, 48));
        if (st.cx - boss.x).abs() > rx || (st.cy - boss.y).abs() > ry {
            let _ = step_move_to(st, &mut self.last_move_ms, boss.x, boss.y, false, now_ms, out_pkts);
            self.set_state("FightApproach", &format!("⚔️ Áp sát {}", boss.name));
            return;
        }

        let Some(sk) = sk_opt else {
            self.set_state("FightWaitCd", &format!("⚔️ Đấm {} ({} HP)", boss.name, boss.hp));
            return;
        };
        if self.last_attack_ms > 0 && now_ms - self.last_attack_ms < 220 {
            self.set_state("FightBoss", &format!("⚔️ Đấm {} ({} HP)", boss.name, boss.hp));
            return;
        }

        if st.selected_skill_tpl != sk.template_id as i16 {
            st.selected_skill_tpl = sk.template_id as i16;
            out_pkts.push(tx::select_skill(sk.template_id as i16));
        }
        st.cdir = if boss.x >= st.cx { 1 } else { -1 };
        if sk.skill_type == 4 {
            out_pkts.push(tx::new_skill_not_focus(sk.template_id, st.cx, st.cy, st.cdir, boss.x, boss.y));
        } else {
            out_pkts.push(tx::attack_char(boss.char_id, st.cdir));
        }
        st.skill_last_use_ms.insert(sk.skill_id, now_ms);
        self.last_attack_ms = now_ms;
        self.set_state("FightBoss", &format!("⚔️ Đấm {} ({} HP)", boss.name, boss.hp));
    }

    fn emit_boss_status_periodic(
        &mut self,
        st: &SessionState,
        camp_id: &str,
        map_id: u16,
        zone_id: i8,
        bosses: &[BossSighting],
        now_ms: i64,
    ) {
        if self.last_status_emit_ms > 0 && now_ms - self.last_status_emit_ms < BOSS_STATUS_INTERVAL_MS {
            return;
        }
        self.last_status_emit_ms = now_ms;
        let (np, mp) = current_zone_counts(st);
        let vip_present = detect_vip_names_present(st, &self.profile.vip_names);
        self.outbound.push(BossOutboundEvent::BossStatus {
            camp_id: camp_id.to_string(),
            map_id,
            zone_id,
            bosses: bosses.to_vec(),
            num_players: np,
            max_players: mp,
            vip_present,
            others_count: st.count_other_players() as i32,
        });
    }

    fn check_and_emit_boss_cleared(
        &mut self,
        camp_id: &str,
        map_id: u16,
        zone_id: i8,
        has_living_boss: bool,
        track_boss_clear: bool,
        now_ms: i64,
    ) {
        if !track_boss_clear || has_living_boss {
            self.no_boss_since_ms = 0;
            return;
        }
        if self.entered_target_zone_ms <= 0 || now_ms - self.entered_target_zone_ms < ZONE_POPULATE_GRACE_MS {
            return;
        }
        if self.no_boss_since_ms == 0 {
            self.no_boss_since_ms = now_ms;
            return;
        }
        if now_ms - self.no_boss_since_ms < NO_BOSS_CONFIRM_MS {
            return;
        }
        if self.last_cleared_emit_ms > 0 && now_ms - self.last_cleared_emit_ms < CLEARED_EMIT_COOLDOWN_MS {
            return;
        }
        self.last_cleared_emit_ms = now_ms;
        self.outbound.push(BossOutboundEvent::BossCleared {
            camp_id: camp_id.to_string(),
            map_id,
            zone_id,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick_camp_zone(
        &mut self,
        st: &mut SessionState,
        world: &Arc<SharedWorld>,
        graph: &Arc<MapGraph>,
        map_id: u16,
        zone_id: i8,
        avoid_zones: &[i8],
        target_names: &[String],
        keep_safe_corner: bool,
        use_shield: bool,
        eat_bean: bool,
        now_ms: i64,
        out_pkts: &mut Vec<Packet>,
    ) {
        if !self.ensure_on_map(st, world, graph, map_id, now_ms, out_pkts) {
            return;
        }
        if !is_offline_map(map_id) {
            if self.last_zone_list_req_ms == 0 || now_ms - self.last_zone_list_req_ms >= 6_000 {
                self.last_zone_list_req_ms = now_ms;
                out_pkts.push(tx::open_ui_zone());
            }
            let desired_z = pick_distinct_camp_zone(st, zone_id, avoid_zones);
            if st.zone_id != desired_z {
                if self.last_zone_req_ms == 0 || now_ms - self.last_zone_req_ms >= 2_000 {
                    self.last_zone_req_ms = now_ms;
                    out_pkts.push(tx::request_change_zone(desired_z));
                }
                self.set_state("CampMove", &format!("🏕️ Tách khu Camp M{} → K{}", map_id, desired_z));
                return;
            }
        }
        if eat_bean {
            let _ = try_eat_bean(
                st,
                world,
                self.profile.eat_bean_hp_pct,
                self.profile.eat_bean_mp_pct,
                &mut self.last_bean_ms,
                now_ms,
                out_pkts,
            );
        }
        if use_shield {
            let _ = try_survival_buffs(st, world, true, &[], &mut self.last_buff_ms, now_ms, out_pkts);
        }
        if keep_safe_corner {
            let (sx, sy) = compute_safe_corner(st, target_names);
            let _ = step_move_to(st, &mut self.last_move_ms, sx, sy, false, now_ms, out_pkts);
        }

        // Instant 0ms visual Boss detection — no waiting for `cmd=93`!
        let bosses = collect_matching_bosses(st, target_names);
        let (np, mp) = current_zone_counts(st);
        if !bosses.is_empty() {
            if self.last_camp_spot_emit_ms == 0 || now_ms - self.last_camp_spot_emit_ms >= 1_500 {
                self.last_camp_spot_emit_ms = now_ms;
                self.outbound.push(BossOutboundEvent::CampBossSpotted {
                    map_id,
                    zone_id: st.zone_id,
                    bosses: bosses.clone(),
                    num_players: np,
                    max_players: mp,
                });
            }
            let b0 = &bosses[0];
            self.set_state(
                "CampSpotted",
                &format!("🎯 Thấy {} tại M{} K{}! Đang gọi dàn...", b0.name, map_id, st.zone_id),
            );
            return;
        }
        self.set_state(
            "CampZone",
            &format!("🏕️ Camp M{} K{} ({}/{}) · Trực Boss 0ms", map_id, st.zone_id, np, mp),
        );
    }
}

/// Pick the assigned camp zone unless full, otherwise the lowest non-full zone not occupied by teammates.
fn pick_distinct_camp_zone(st: &SessionState, preferred: i8, avoid: &[i8]) -> i8 {
    let pref_full = st
        .zones
        .iter()
        .find(|z| z.zone_id == preferred)
        .map(|z| z.num_players >= z.max_players.max(15))
        .unwrap_or(false);
    if !pref_full && !avoid.contains(&preferred) {
        return preferred;
    }
    if !avoid.contains(&st.zone_id) {
        let cur_full = st
            .zones
            .iter()
            .find(|z| z.zone_id == st.zone_id)
            .map(|z| z.num_players >= z.max_players.max(15))
            .unwrap_or(false);
        if !cur_full && st.zone_id >= 0 {
            return st.zone_id;
        }
    }
    if let Some(alt) = st
        .zones
        .iter()
        .filter(|z| z.zone_id >= 0 && !avoid.contains(&z.zone_id) && z.num_players < z.max_players.max(15))
        .min_by_key(|z| (z.num_players, z.zone_id))
    {
        return alt.zone_id;
    }
    for cand in 0..=20i8 {
        if !avoid.contains(&cand) {
            return cand;
        }
    }
    preferred.max(0)
}

fn current_zone_counts(st: &SessionState) -> (i8, i8) {
    if let Some(z) = st.zones.iter().find(|z| z.zone_id == st.zone_id) {
        return (z.num_players, z.max_players.max(15));
    }
    let est = (st.count_other_players() + 1).min(127) as i8;
    (est, 15)
}

fn pick_adjacent_zone(st: &SessionState, avoid: i8) -> i8 {
    if let Some(best) = st
        .zones
        .iter()
        .filter(|z| z.zone_id >= 0 && z.zone_id != avoid && z.num_players < z.max_players.max(15))
        .min_by_key(|z| z.num_players)
    {
        return best.zone_id;
    }
    if avoid == 0 { 1 } else { 0 }
}

fn detect_vip_names_present(st: &SessionState, vip_names: &[String]) -> Vec<String> {
    if vip_names.is_empty() {
        return Vec::new();
    }
    let folded_vips: Vec<(String, &str)> = vip_names
        .iter()
        .map(|v| (fold_vi(v), v.as_str()))
        .filter(|(f, _)| !f.is_empty())
        .collect();
    let mut found = Vec::new();
    for (fv, orig) in &folded_vips {
        let self_match = fold_vi(&st.char_name) == *fv;
        let other_match = st
            .others
            .iter()
            .any(|c| c.char_id > 0 && !c.is_die && fold_vi(&c.name) == *fv);
        if self_match || other_match {
            found.push((*orig).to_string());
        }
    }
    found
}
