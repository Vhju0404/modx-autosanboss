//! Core Boss Hunter & Zone Locker FSM (`BotFsm`) running inside `nro-swarm`.
//! Execution mode implementations live in `boss_fsm_modes.rs`.

use std::sync::Arc;

use crate::bot::boss_catalog::{parse_boss_notify, required_task_for_map, ParsedBossNotify};
use crate::bot::boss_combat::try_eat_bean;
use crate::bot::profile::{BossBotProfile, BossDirective, BossOutboundEvent};
use crate::proto::codec::Packet;
use crate::proto::tx;
use crate::state::{ScreenPhase, SessionState};
use crate::world::graph::MapGraph;
use crate::world::shared::SharedWorld;
use crate::world::xmap::Navigator;

pub const ZONE_POPULATE_GRACE_MS: i64 = 2_500;
pub const NO_BOSS_CONFIRM_MS: i64 = 3_500;
pub const SWEEP_INSPECT_MS: i64 = 2_000;
pub const CLEARED_EMIT_COOLDOWN_MS: i64 = 4_000;
pub const BOSS_STATUS_INTERVAL_MS: i64 = 1_200;
pub const LOOT_WINDOW_AFTER_KILL_MS: i64 = 4_000;

pub struct BotFsm {
    pub profile: BossBotProfile,
    pub directive: BossDirective,
    pub nav: Navigator,
    pub state_name: String,
    pub state_detail: String,
    pub paused_by_viewer: bool,
    pub outbound: Vec<BossOutboundEvent>,

    pub(crate) sweep_idx: usize,
    pub(crate) sweep_zone_entered_ms: i64,
    pub(crate) sweep_last_req_ms: i64,
    pub(crate) sweep_last_zone_list_ms: i64,
    pub(crate) sweep_reported_found: bool,

    pub(crate) entered_target_zone_ms: i64,
    pub(crate) no_boss_since_ms: i64,
    pub(crate) last_cleared_emit_ms: i64,
    pub(crate) last_status_emit_ms: i64,
    pub(crate) last_zone_req_ms: i64,
    pub(crate) last_zone_list_req_ms: i64,
    pub(crate) last_move_ms: i64,
    pub(crate) last_pick_ms: i64,
    pub(crate) last_attack_ms: i64,
    pub(crate) last_buff_ms: i64,
    pub(crate) last_bean_ms: i64,
    pub(crate) last_revive_ms: i64,
    pub(crate) last_ground_recover_ms: i64,
    pub(crate) last_boss_seen_ms: i64,
    pub(crate) last_camp_spot_emit_ms: i64,
    pub(crate) last_unreachable_key: (u16, i16),
}

impl BotFsm {
    pub fn new(profile: BossBotProfile) -> Self {
        let init_dir = BossDirective::IdleWait { wait_map_id: profile.wait_map_id };
        Self {
            profile,
            directive: init_dir,
            nav: Navigator::default(),
            state_name: "IdleWait".into(),
            state_detail: "Chờ sóng Boss".into(),
            paused_by_viewer: false,
            outbound: Vec::new(),
            sweep_idx: 0,
            sweep_zone_entered_ms: 0,
            sweep_last_req_ms: 0,
            sweep_last_zone_list_ms: 0,
            sweep_reported_found: false,
            entered_target_zone_ms: 0,
            no_boss_since_ms: 0,
            last_cleared_emit_ms: 0,
            last_status_emit_ms: 0,
            last_zone_req_ms: 0,
            last_zone_list_req_ms: 0,
            last_move_ms: 0,
            last_pick_ms: 0,
            last_attack_ms: 0,
            last_buff_ms: 0,
            last_bean_ms: 0,
            last_revive_ms: 0,
            last_ground_recover_ms: 0,
            last_boss_seen_ms: 0,
            last_camp_spot_emit_ms: 0,
            last_unreachable_key: (0, -1),
        }
    }

    pub fn set_directive(&mut self, dir: BossDirective, st: &SessionState, now_ms: i64) {
        let same_camp_zone = match (&self.directive, &dir) {
            (
                BossDirective::LockZone { camp_id: a, map_id: ma, zone_id: za, .. },
                BossDirective::LockZone { camp_id: b, map_id: mb, zone_id: zb, .. },
            )
            | (
                BossDirective::FightBoss { camp_id: a, map_id: ma, zone_id: za, .. },
                BossDirective::FightBoss { camp_id: b, map_id: mb, zone_id: zb, .. },
            ) => a == b && ma == mb && za == zb,
            (
                BossDirective::SweepZones { hunt_id: a, map_id: ma, zones: za, .. },
                BossDirective::SweepZones { hunt_id: b, map_id: mb, zones: zb, .. },
            ) => a == b && ma == mb && za == zb,
            (
                BossDirective::CampZone { map_id: ma, zone_id: za, .. },
                BossDirective::CampZone { map_id: mb, zone_id: zb, .. },
            ) => ma == mb && za == zb,
            _ => false,
        };
        self.directive = dir;
        if !same_camp_zone {
            self.sweep_idx = 0;
            self.sweep_zone_entered_ms = 0;
            self.sweep_last_req_ms = 0;
            self.sweep_reported_found = false;
            self.entered_target_zone_ms = 0;
            self.no_boss_since_ms = 0;
            self.last_cleared_emit_ms = 0;
            self.last_zone_req_ms = 0;
            self.last_unreachable_key = (0, -1);
            if st.in_world() {
                match &self.directive {
                    BossDirective::LockZone { map_id, zone_id, .. }
                    | BossDirective::FightBoss { map_id, zone_id, .. }
                        if st.map_id == *map_id && st.zone_id == *zone_id =>
                    {
                        self.entered_target_zone_ms = now_ms;
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn on_map_loaded(&mut self, map_id: u16, zone_id: i8, now_ms: i64) {
        self.nav.on_map_loaded(map_id, now_ms);
        self.sweep_zone_entered_ms = now_ms;
        match &self.directive {
            BossDirective::LockZone { map_id: tm, zone_id: tz, .. }
            | BossDirective::FightBoss { map_id: tm, zone_id: tz, .. } => {
                if map_id == *tm && zone_id == *tz {
                    self.entered_target_zone_ms = now_ms;
                    self.no_boss_since_ms = 0;
                } else {
                    self.entered_target_zone_ms = 0;
                    self.no_boss_since_ms = 0;
                }
            }
            _ => {}
        }
    }

    pub fn take_outbound(&mut self) -> Vec<BossOutboundEvent> {
        std::mem::take(&mut self.outbound)
    }

    pub fn tick(
        &mut self,
        st: &mut SessionState,
        world: &Arc<SharedWorld>,
        graph: &Arc<MapGraph>,
        now_ms: i64,
        out_pkts: &mut Vec<Packet>,
    ) {
        self.drain_raw_boss_notifies(st, world);
        if st.phase != ScreenPhase::InWorld || st.is_loading_map || st.char_name.is_empty() {
            return;
        }
        if st.transport_pending {
            if st.transport_sent_ms == 0 || now_ms - st.transport_sent_ms >= 900 {
                st.transport_sent_ms = now_ms;
                out_pkts.push(tx::transport_now());
            }
            self.set_state("Transport", "Đang skip tàu vũ trụ...");
            return;
        }
        if self.paused_by_viewer {
            self.set_state("ManualPause", "Tạm dừng (F3 điều khiển tay)");
            return;
        }
        if st.is_die || st.hp <= 0 {
            if self.last_revive_ms == 0 || now_ms - self.last_revive_ms >= 2_000 {
                self.last_revive_ms = now_ms;
                out_pkts.push(tx::return_town_from_dead());
            }
            self.set_state("Revive", "Chết -> Về nhà (0 ngọc) để dự bị trám slot");
            return;
        }
        if let Some(glabel) = crate::world::ground_guard::try_recover_underground(
            st,
            now_ms,
            &mut self.last_ground_recover_ms,
            out_pkts,
        ) {
            self.set_state("GroundRecover", &glabel);
            return;
        }
        if self.profile.eat_bean {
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

        let dir = self.directive.clone();
        match dir {
            BossDirective::IdleWait { wait_map_id } => {
                self.tick_idle_wait(st, world, graph, wait_map_id, now_ms, out_pkts);
            }
            BossDirective::CampZone {
                map_id,
                zone_id,
                avoid_zones,
                target_names,
                keep_safe_corner,
                use_shield,
                eat_bean,
            } => {
                self.tick_camp_zone(
                    st,
                    world,
                    graph,
                    map_id,
                    zone_id,
                    &avoid_zones,
                    &target_names,
                    keep_safe_corner,
                    use_shield,
                    eat_bean,
                    now_ms,
                    out_pkts,
                );
            }
            BossDirective::SweepZones { hunt_id, map_id, zones, target_names, group_id } => {
                self.tick_sweep(st, world, graph, &hunt_id, map_id, &zones, &target_names, &group_id, now_ms, out_pkts);
            }
            BossDirective::LockZone { camp_id, map_id, zone_id, target_names, keep_safe_corner, use_shield, eat_bean } => {
                self.tick_lock_zone(st, world, graph, &camp_id, map_id, zone_id, &target_names, keep_safe_corner, use_shield, eat_bean, now_ms, out_pkts);
            }
            BossDirective::StandbyReserve { camp_id, map_id, avoid_zone_id } => {
                self.tick_standby_or_yield(st, world, graph, &camp_id, map_id, avoid_zone_id, false, now_ms, out_pkts);
            }
            BossDirective::YieldSlot { camp_id, map_id, avoid_zone_id, .. } => {
                self.tick_standby_or_yield(st, world, graph, &camp_id, map_id, avoid_zone_id, true, now_ms, out_pkts);
            }
            BossDirective::FightBoss { camp_id, map_id, zone_id, target_names, stop_hp_pct, auto_loot, use_buffs } => {
                self.tick_fight_boss(st, world, graph, &camp_id, map_id, zone_id, &target_names, stop_hp_pct, auto_loot, use_buffs, now_ms, out_pkts);
            }
        }
    }

    fn drain_raw_boss_notifies(&mut self, st: &mut SessionState, world: &Arc<SharedWorld>) {
        if st.pending_boss_notifies.is_empty() {
            return;
        }
        let dyn_names = world.meta.read().map(|m| m.map_names.clone()).unwrap_or_default();
        let batch = std::mem::take(&mut st.pending_boss_notifies);
        for raw in batch {
            if let Some(parsed) = parse_boss_notify(&raw, &dyn_names) {
                match parsed {
                    ParsedBossNotify::Spawn { boss_name, map_name, map_id, zone_hint } => {
                        self.outbound.push(BossOutboundEvent::BossNotify {
                            raw_msg: raw,
                            kind: "spawn".into(),
                            boss_name,
                            map_name,
                            map_id,
                            zone_hint,
                            killer: String::new(),
                        });
                    }
                    ParsedBossNotify::Kill { killer, boss_name } => {
                        self.outbound.push(BossOutboundEvent::BossNotify {
                            raw_msg: raw,
                            kind: "kill".into(),
                            boss_name,
                            map_name: String::new(),
                            map_id: -1,
                            zone_hint: -1,
                            killer,
                        });
                    }
                }
            }
        }
    }

    pub(crate) fn ensure_on_map(
        &mut self,
        st: &mut SessionState,
        world: &Arc<SharedWorld>,
        graph: &Arc<MapGraph>,
        target_map: u16,
        now_ms: i64,
        out_pkts: &mut Vec<Packet>,
    ) -> bool {
        if st.map_id == target_map {
            self.nav.cancel();
            return true;
        }
        let req_task = required_task_for_map(target_map);
        if req_task > 0 && st.task.task_id > 0 && st.task.task_id < req_task {
            let key = (target_map, st.task.task_id);
            if self.last_unreachable_key != key {
                self.last_unreachable_key = key;
                self.outbound.push(BossOutboundEvent::MapUnreachable {
                    map_id: target_map,
                    required_task_id: req_task,
                    current_task_id: st.task.task_id,
                });
            }
            self.set_state("MapGated", &format!("Thiếu NV vào M{} (cần NV#{}, hiện NV#{})", target_map, req_task, st.task.task_id));
            return false;
        }
        self.nav.goto(target_map, st.map_id);
        out_pkts.extend(self.nav.tick(st, graph, world, now_ms));
        self.set_state("Xmap", &format!("Di chuyển → M{}", target_map));
        false
    }

    fn tick_idle_wait(
        &mut self,
        st: &mut SessionState,
        world: &Arc<SharedWorld>,
        graph: &Arc<MapGraph>,
        wait_map_id: i32,
        now_ms: i64,
        out_pkts: &mut Vec<Packet>,
    ) {
        if wait_map_id >= 0 && st.map_id != wait_map_id as u16 {
            let _ = self.ensure_on_map(st, world, graph, wait_map_id as u16, now_ms, out_pkts);
            return;
        }
        self.set_state("IdleWait", &format!("Đứng chờ sóng Boss (M{} K{})", st.map_id, st.zone_id));
    }

    pub(crate) fn set_state(&mut self, name: &str, detail: &str) {
        self.state_name = name.to_string();
        self.state_detail = detail.to_string();
    }
}
