use std::path::Path;
use std::sync::Arc;

use crate::bot::boss_catalog::{
    boss_name_matches, find_preset, is_benign_type_pk5, is_hostile_boss_char, parse_boss_notify,
    resolve_boss_map_id, ParsedBossNotify,
};
use crate::bot::boss_combat::{compute_safe_corner, should_hold_fire_for_lasthit};
use crate::bot::boss_fsm::BotFsm;
use crate::bot::profile::{BossBotProfile, BossDirective, BossOutboundEvent};
use crate::proto::codec::{Packet, Writer};
use crate::proto::rx::handle_packet;
use crate::state::{OtherCharState, ScreenPhase, SessionState, ZoneEntry};
use crate::world::graph::MapGraph;
use crate::world::shared::{MapGrid, SharedWorld, SkillMeta};

fn make_test_state(map_id: u16, zone_id: i8) -> SessionState {
    let mut st = SessionState::default();
    st.phase = ScreenPhase::InWorld;
    st.char_id = 10;
    st.char_name = "Clone01".into();
    st.hp = 100_000;
    st.hp_max = 100_000;
    st.mp = 100_000;
    st.mp_max = 100_000;
    st.map_id = map_id;
    st.zone_id = zone_id;
    st.cx = 300;
    st.cy = 336;
    st.task.task_id = 35;
    st.map_grid = Some(Arc::new(MapGrid {
        tmw: 50,
        tmh: 20,
        maps: vec![0; 1000],
    }));
    st
}

#[test]
fn tdst_fide_vs_namec_disjoint_and_duplicate_map_traps_locked() {
    let fide = find_preset("tdst_fide").unwrap();
    let namec = find_preset("tdst_namec").unwrap();
    for m in fide.allowed_maps {
        assert!(!namec.allowed_maps.contains(m), "TDST Fide & Namec must not overlap on map {}", m);
    }

    // Trap 1: "Trạm tàu vũ trụ" (24/25/26) + TDST => MUST resolve to 25 (Namec), NEVER 24 (Earth)!
    assert_eq!(resolve_boss_map_id("Số 4", "Trạm tàu vũ trụ", &[]), 25);
    assert_eq!(resolve_boss_map_id("Tiểu Đội Trưởng", "Trạm tàu vũ trụ", &[]), 25);

    // Trap 2: "Vách núi Moori" (40/43) => MUST skip 40 and resolve to 43!
    assert_eq!(resolve_boss_map_id("Số 2", "Vách núi Moori", &[]), 43);

    // Whole-word boss match: "so 4" matches "Số 4" but NOT "Số 40"
    assert!(boss_name_matches("Số 4", "so 4"));
    assert!(!boss_name_matches("Số 40", "so 4"));

    // Parse spawn + kill from cmd=93
    let sp = parse_boss_notify("!BOSS Số 4 vừa xuất hiện tại Núi khỉ đen.", &[]).unwrap();
    assert_eq!(
        sp,
        ParsedBossNotify::Spawn {
            boss_name: "Số 4".into(),
            map_name: "Núi khỉ đen".into(),
            map_id: 82,
            zone_hint: -1,
        }
    );
    let sp_nm = parse_boss_notify("BOSS Tiểu Đội Trưởng vừa xuất hiện tại Trạm tàu vũ trụ", &[]).unwrap();
    assert_eq!(
        sp_nm,
        ParsedBossNotify::Spawn {
            boss_name: "Tiểu Đội Trưởng".into(),
            map_name: "Trạm tàu vũ trụ".into(),
            map_id: 25,
            zone_hint: -1,
        }
    );
    let kl = parse_boss_notify("HieuPro: Đã tiêu diệt được Fide đại ca 2 mọi người đều ngưỡng mộ.", &[]).unwrap();
    assert_eq!(
        kl,
        ParsedBossNotify::Kill {
            killer: "HieuPro".into(),
            boss_name: "Fide đại ca 2".into(),
        }
    );
}

#[test]
fn rx_cmd_93_captured_immediately_without_scrolling_queue_delay() {
    let world = SharedWorld::load(Path::new("."));
    let graph = Arc::new(MapGraph::nro_default());
    let mut st = make_test_state(79, 2);

    let mut w = Writer::with_capacity(64);
    w.write_utf("!BOSS Xên hoàn thiện vừa xuất hiện tại Thị trấn Ginder");
    let pkt = Packet { cmd: 93, data: w.into_bytes() };
    let _ = handle_packet(&pkt, &mut st, &world, 1000);
    assert_eq!(st.pending_boss_notifies.len(), 1);

    let mut fsm = BotFsm::new(BossBotProfile::default());
    let mut out = Vec::new();
    fsm.tick(&mut st, &world, &graph, 1050, &mut out);
    let evs = fsm.take_outbound();
    assert_eq!(evs.len(), 1);
    match &evs[0] {
        BossOutboundEvent::BossNotify { kind, boss_name, map_id, .. } => {
            assert_eq!(kind, "spawn");
            assert_eq!(boss_name, "Xên hoàn thiện");
            assert_eq!(*map_id, 100);
        }
        other => panic!("unexpected event: {:?}", other),
    }
}

#[test]
fn benign_type_pk5_excluded_from_hostile_bosses() {
    assert!(is_benign_type_pk5("Ăn trộm 12", 500_000));
    assert!(is_benign_type_pk5("Xinbato", 500_000));
    assert!(is_benign_type_pk5("Ở dơ 1", 500_000));
    assert!(!is_benign_type_pk5("Black Goku", 50_000_000));

    let benign = OtherCharState {
        char_id: 99, clan_id: -1, name: "Ăn trộm 5".into(), gender: 0,
        type_pk: 5, c_flag: 0, hp: 500_000, max_hp: 500_000, x: 200, y: 300, is_die: false,
    };
    assert!(!is_hostile_boss_char(&benign, 10));
}

#[test]
fn sweep_skips_full_zones_and_reports_empty_and_found() {
    let world = SharedWorld::load(Path::new("."));
    let graph = Arc::new(MapGraph::nro_default());
    let mut st = make_test_state(82, 0);
    st.zones = vec![
        ZoneEntry { zone_id: 0, num_players: 2, max_players: 15 },
        ZoneEntry { zone_id: 1, num_players: 15, max_players: 15 }, // FULL!
        ZoneEntry { zone_id: 2, num_players: 3, max_players: 15 },
    ];
    st.zones_updated_ms = 1000;

    let mut fsm = BotFsm::new(BossBotProfile::default());
    fsm.set_directive(
        BossDirective::SweepZones {
            hunt_id: "h1".into(),
            map_id: 82,
            zones: vec![1, 2],
            target_names: vec!["so 4".into()],
            group_id: "tdst_fide".into(),
        },
        &st,
        1000,
    );

    // Tick 1: zone 1 is full (15/15) -> immediately reports `full` and advances to zone 2!
    let mut out = Vec::new();
    fsm.tick(&mut st, &world, &graph, 1100, &mut out);
    let evs = fsm.take_outbound();
    assert!(matches!(&evs[0], BossOutboundEvent::ZoneScanResult { zone_id: 1, status, .. } if status == "full"));

    // Tick 2: sends cmd=21 to zone 2
    out.clear();
    fsm.tick(&mut st, &world, &graph, 1200, &mut out);
    assert!(out.iter().any(|p| p.cmd == 21 && p.data == vec![2]));

    // Enter zone 2 with Boss Số 4 alive -> immediately reports `found`!
    st.zone_id = 2;
    fsm.on_map_loaded(82, 2, 1400);
    st.others.push(OtherCharState {
        char_id: 500, clan_id: -1, name: "Số 4".into(), gender: 0,
        type_pk: 5, c_flag: 0, hp: 500_000, max_hp: 500_000, x: 600, y: 336, is_die: false,
    });
    out.clear();
    fsm.tick(&mut st, &world, &graph, 1500, &mut out);
    let evs2 = fsm.take_outbound();
    assert!(matches!(&evs2[0], BossOutboundEvent::ZoneScanResult { zone_id: 2, status, bosses, .. } if status == "found" && bosses.len() == 1));
}

#[test]
fn lock_zone_never_attacks_boss_moves_to_safe_corner_and_detects_vip() {
    let world = SharedWorld::load(Path::new("."));
    let graph = Arc::new(MapGraph::nro_default());
    let mut st = make_test_state(92, 5);
    st.cx = 900;
    st.others.push(OtherCharState {
        char_id: 700, clan_id: -1, name: "Black Goku".into(), gender: 0,
        type_pk: 5, c_flag: 0, hp: 10_000_000, max_hp: 10_000_000, x: 920, y: 336, is_die: false,
    });
    st.others.push(OtherCharState {
        char_id: 701, clan_id: -1, name: "AccChinhVIP".into(), gender: 0,
        type_pk: 0, c_flag: 0, hp: 500_000, max_hp: 500_000, x: 400, y: 336, is_die: false,
    });

    let mut prof = BossBotProfile::default();
    prof.vip_names = vec!["AccChinhVIP".into()];
    let mut fsm = BotFsm::new(prof);
    fsm.set_directive(
        BossDirective::LockZone {
            camp_id: "c1".into(),
            map_id: 92,
            zone_id: 5,
            target_names: vec!["black goku".into()],
            keep_safe_corner: true,
            use_shield: false,
            eat_bean: false,
        },
        &st,
        1000,
    );

    let (sx, _) = compute_safe_corner(&st, &["black goku".into()]);
    assert!(sx < 200, "safe corner should be opposite side from boss at x=920, got {}", sx);

    let mut out = Vec::new();
    fsm.tick(&mut st, &world, &graph, 1200, &mut out);
    // Must NEVER emit attack_char (-60) during LockZone!
    assert!(!out.iter().any(|p| p.cmd == -60));
    let evs = fsm.take_outbound();
    assert!(evs.iter().any(|e| matches!(e, BossOutboundEvent::BossStatus { vip_present, .. } if vip_present == &vec!["AccChinhVIP".to_string()])));
}

#[test]
fn fight_boss_holds_fire_for_vip_lasthit_and_vip_finishes() {
    assert!(should_hold_fire_for_lasthit(40_000, 1_000_000, 5, "worker"));
    assert!(!should_hold_fire_for_lasthit(40_000, 1_000_000, 5, "vip"));
    assert!(!should_hold_fire_for_lasthit(300_000, 1_000_000, 5, "worker"));

    let world = SharedWorld::load(Path::new("."));
    {
        let mut m = world.meta.write().unwrap();
        m.skills.insert(1701, SkillMeta {
            skill_id: 1701, template_id: 17, name: "Liên hoàn".into(), skill_type: 1, point: 1,
            mana_use_type: 0, mana_use: 10, cooldown_ms: 330, dx: 120, dy: 100, max_fight: 1, damage: 1000,
        });
    }
    let graph = Arc::new(MapGraph::nro_default());
    let mut st = make_test_state(80, 4);
    st.skill_ids = vec![1701];
    st.others.push(OtherCharState {
        char_id: 800, clan_id: -1, name: "Fide đại ca 3".into(), gender: 0,
        type_pk: 5, c_flag: 0, hp: 30_000, max_hp: 1_000_000, x: 320, y: 336, is_die: false,
    });

    // Worker holds fire at 3% <= 5%
    let mut fsm_w = BotFsm::new(BossBotProfile::default());
    fsm_w.set_directive(
        BossDirective::FightBoss {
            camp_id: "c2".into(), map_id: 80, zone_id: 4,
            target_names: vec!["fide".into()], stop_hp_pct: 5, auto_loot: true, use_buffs: false,
        },
        &st,
        1000,
    );
    let mut out = Vec::new();
    fsm_w.tick(&mut st, &world, &graph, 1200, &mut out);
    assert!(!out.iter().any(|p| p.cmd == -60), "worker must hold fire at 3% HP <= 5%");
    assert_eq!(fsm_w.state_name, "HoldLastHit");

    // VIP fires and finishes!
    let mut prof_vip = BossBotProfile::default();
    prof_vip.role = "vip".into();
    let mut fsm_v = BotFsm::new(prof_vip);
    fsm_v.set_directive(
        BossDirective::FightBoss {
            camp_id: "c2".into(), map_id: 80, zone_id: 4,
            target_names: vec!["fide".into()], stop_hp_pct: 5, auto_loot: true, use_buffs: false,
        },
        &st,
        1000,
    );
    out.clear();
    fsm_v.tick(&mut st, &world, &graph, 1200, &mut out);
    assert!(out.iter().any(|p| p.cmd == -60), "VIP must execute Last-Hit");
}

#[test]
fn low_task_account_emits_map_unreachable_instead_of_looping_on_future_map() {
    let world = SharedWorld::load(Path::new("."));
    let graph = Arc::new(MapGraph::nro_default());
    let mut st = make_test_state(27, 0);
    st.task.task_id = 17; // < 25 required for Future (92..103)!

    let mut fsm = BotFsm::new(BossBotProfile::default());
    fsm.set_directive(
        BossDirective::LockZone {
            camp_id: "c3".into(), map_id: 92, zone_id: 3,
            target_names: vec!["black goku".into()], keep_safe_corner: true, use_shield: false, eat_bean: false,
        },
        &st,
        1000,
    );
    let mut out = Vec::new();
    fsm.tick(&mut st, &world, &graph, 1200, &mut out);
    let evs = fsm.take_outbound();
    assert!(matches!(
        &evs[0],
        BossOutboundEvent::MapUnreachable { map_id: 92, required_task_id: 25, current_task_id: 17 }
    ));
}

#[test]
fn three_planet_combo_respects_selected_skills_and_exact_v250_buff_codes() {
    use crate::bot::boss_combat::{pick_boss_attack_skill, try_survival_buffs};

    let world = SharedWorld::load(Path::new("."));
    {
        let mut m = world.meta.write().unwrap();
        for (sid, tid, name, stype, dmg, cd) in [
            (901i16, 9i8, "Kaioken", 1i8, 1500i16, 500i32),
            (1901, 19, "Khiên", 2, 0, 30_000),
            (1301, 13, "Biến khỉ", 2, 0, 60_000),
            (1401, 14, "Tự phát nổ", 2, 0, 60_000),
        ] {
            m.skills.insert(sid, SkillMeta {
                skill_id: sid, template_id: tid, name: name.into(), skill_type: stype, point: 1,
                mana_use_type: 0, mana_use: 10, cooldown_ms: cd, dx: 120, dy: 100, max_fight: 1, damage: dmg,
            });
        }
    }
    let mut st = make_test_state(80, 1);
    st.skill_ids = vec![901, 1901, 1301, 1401];

    // 1. Kaioken (#9) selectable when ticked in 3-planet combo
    let mut prof = BossBotProfile::default();
    prof.attack_skill_ids = vec![9, 19, 13];
    let atk = pick_boss_attack_skill(&st, &prof, &world, 1000).expect("kaioken selected");
    assert_eq!(atk.template_id, 9);

    // 2. Shield (#19) sends skill_not_focus(9), Monkey (#13) sends skill_not_focus(6), Explode (#14) NOT fired unless ticked
    let mut last_buff = 0i64;
    let mut out = Vec::new();
    let b1 = try_survival_buffs(&mut st, &world, false, &prof.attack_skill_ids, &mut last_buff, 1000, &mut out);
    assert_eq!(b1, Some("Khiên năng lượng"));
    assert!(out.iter().any(|p| p.cmd == -45 && p.data == vec![9]));

    out.clear();
    let b2 = try_survival_buffs(&mut st, &world, false, &prof.attack_skill_ids, &mut last_buff, 2000, &mut out);
    assert_eq!(b2, Some("Biến khỉ"));
    assert!(out.iter().any(|p| p.cmd == -45 && p.data == vec![6]));

    out.clear();
    let b3 = try_survival_buffs(&mut st, &world, false, &prof.attack_skill_ids, &mut last_buff, 3000, &mut out);
    assert_eq!(b3, None, "Explode #14 must NEVER fire unless explicitly ticked");

    out.clear();
    let b4 = try_survival_buffs(&mut st, &world, false, &[14], &mut last_buff, 4000, &mut out);
    assert_eq!(b4, Some("Tự Phát Nổ"));
    assert!(out.iter().any(|p| p.cmd == -45 && p.data == vec![7]));
}

#[test]
fn camp_zone_separates_from_teammates_and_spots_boss_without_cmd93() {
    let world = SharedWorld::load(Path::new("."));
    let graph = Arc::new(MapGraph::nro_default());
    let mut st = make_test_state(82, 0); // Currently collided on K0 with a teammate!
    st.zones = vec![
        ZoneEntry { zone_id: 0, num_players: 4, max_players: 15 },
        ZoneEntry { zone_id: 1, num_players: 15, max_players: 15 }, // Assigned K1 is FULL!
        ZoneEntry { zone_id: 2, num_players: 1, max_players: 15 },
    ];

    let mut fsm = BotFsm::new(BossBotProfile::default());
    fsm.set_directive(
        BossDirective::CampZone {
            map_id: 82,
            zone_id: 1,
            avoid_zones: vec![0],
            target_names: vec!["số 4".into(), "số 3".into()],
            keep_safe_corner: true,
            use_shield: false,
            eat_bean: false,
        },
        &st,
        1000,
    );

    let mut out = Vec::new();
    fsm.tick(&mut st, &world, &graph, 1200, &mut out);
    // K0 is avoided and K1 is full -> must jump to K2!
    let zreq = out.iter().find(|p| p.cmd == 21).expect("must request zone switch off collided K0");
    assert_eq!(zreq.data[0] as i8, 2, "must pick non-full distinct zone K2");

    // Once settled on K2 and Số 4 spawns (WITHOUT any cmd=93!) -> must emit CampBossSpotted immediately & NEVER attack!
    st.zone_id = 2;
    st.others.push(OtherCharState {
        char_id: 991, clan_id: -1, name: "Số 4".into(), gender: 0,
        type_pk: 5, c_flag: 0, hp: 500_000, max_hp: 500_000, x: 400, y: 336, is_die: false,
    });
    out.clear();
    fsm.tick(&mut st, &world, &graph, 1600, &mut out);
    assert!(!out.iter().any(|p| p.cmd == -60), "CampZone must NEVER attack boss");
    let evs = fsm.take_outbound();
    assert!(evs.iter().any(|e| matches!(
        e,
        BossOutboundEvent::CampBossSpotted { map_id: 82, zone_id: 2, bosses, .. }
        if bosses.len() == 1 && bosses[0].name == "Số 4"
    )));
}
