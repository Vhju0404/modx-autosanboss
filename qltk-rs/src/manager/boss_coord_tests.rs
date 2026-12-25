use nro_swarm::bot::profile::{BossDirective, BossSighting};

use crate::manager::boss_coord::{compute_target_inside, BossCoordinator, OnlineAccountInfo};
use crate::model::AppSettings;

fn make_worker(id: &str, srv: &str, map_id: i32, zone_id: i8, is_die: bool) -> OnlineAccountInfo {
    OnlineAccountInfo {
        account_id: id.into(),
        username: id.into(),
        char_name: id.into(),
        server_id: srv.into(),
        role: "worker".into(),
        map_id,
        zone_id,
        in_world: true,
        is_die,
        unreachable_maps: Vec::new(),
    }
}

#[test]
fn tdst_fide_ignores_namec_spawn_and_namec_preset_accepts_it() {
    let mut coord = BossCoordinator::default();
    let mut cfg = AppSettings::default();
    cfg.enabled_presets = vec!["tdst_fide".into()]; // ONLY Fide enabled!

    // Spawn on Namec M25 (Trạm tàu vũ trụ NM) -> MUST NOT start hunt!
    coord.on_boss_notify("sv7", "spawn", "Số 4", "Trạm tàu vũ trụ", 25, -1, "", "raw", &cfg, 1000);
    let (hunts, _, _, radar) = coord.build_views(&cfg, 1000);
    assert!(hunts.is_empty(), "tdst_fide must ignore TDST spawn on Namec M25");
    assert_eq!(radar.len(), 1);
    assert_eq!(radar[0].group_id, "tdst_namec");

    // Spawn on Fide M82 (Núi khỉ đen) -> MUST start hunt!
    coord.on_boss_notify("sv7", "spawn", "Số 4", "Núi khỉ đen", 82, -1, "", "raw", &cfg, 2000);
    let (hunts2, _, _, _) = coord.build_views(&cfg, 2000);
    assert_eq!(hunts2.len(), 1);
    assert_eq!(hunts2[0].map_id, 82);
    assert_eq!(hunts2[0].group_id, "tdst_fide");
}

#[test]
fn kill_feed_cancels_blind_sweep_but_never_kills_live_locked_campaign() {
    let mut coord = BossCoordinator::default();
    let mut cfg = AppSettings::default();
    cfg.enabled_presets = vec!["tdst_fide".into()];

    // 1. Start blind sweep on M82 -> kill feed arrives -> cancels hunt immediately!
    coord.on_boss_notify("sv7", "spawn", "Số 4", "Núi khỉ đen", 82, -1, "", "raw", &cfg, 1000);
    assert_eq!(coord.build_views(&cfg, 1000).0.len(), 1);
    coord.on_boss_notify("sv7", "kill", "Số 4", "", -1, -1, "PlayerX", "kill", &cfg, 2000);
    assert!(coord.build_views(&cfg, 2000).0.is_empty(), "kill-feed must cancel blind sweep");

    // 2. Active locked campaign with live eyes -> kill-feed of same boss name (e.g. Namec) MUST NOT cancel it!
    let cid = coord.start_manual_campaign("sv7", 82, 5, "lock", "Số 4 Nappa", vec!["so 4".into()], 0, 3000);
    coord.on_boss_notify("sv7", "kill", "Số 4", "", -1, -1, "OtherGuy", "kill", &cfg, 4000);
    let (_, camps, _, _) = coord.build_views(&cfg, 4000);
    assert_eq!(camps.len(), 1);
    assert_eq!(camps[0].camp_id, cid);
}

#[test]
fn zone_lock_reserves_vip_slot_locks_full_when_vip_enters_and_promotes_reserve_on_death() {
    assert_eq!(compute_target_inside("lock", 15, 0, 1, false), 14);
    assert_eq!(compute_target_inside("lock", 15, 1, 1, false), 15);
    assert_eq!(compute_target_inside("lock", 15, 1, 1, true), 14); // 1-click Yield opens 1 slot!

    let mut coord = BossCoordinator::default();
    let mut cfg = AppSettings::default();
    cfg.vip_reserve_slots = 1;
    let cid = coord.start_manual_campaign("sv1", 92, 4, "lock", "Black Goku Tương Lai", vec!["black goku".into()], 0, 1000);

    // 16 workers online for a 15-cap zone -> 14 LockZone (reserving 1 for VIP) + 2 StandbyReserve!
    let mut fleet: Vec<OnlineAccountInfo> = (1..=16)
        .map(|i| make_worker(&format!("w{:02}", i), "sv1", 92, if i <= 14 { 4 } else { 3 }, false))
        .collect();
    let plan1 = coord.reconcile(&fleet, &cfg, 1500);
    let locked1 = plan1.directives.values().filter(|d| matches!(d, BossDirective::LockZone { zone_id: 4, .. })).count();
    let standby1 = plan1.directives.values().filter(|d| matches!(d, BossDirective::StandbyReserve { avoid_zone_id: 4, .. })).count();
    assert_eq!(locked1, 14);
    assert_eq!(standby1, 2);

    // VIP enters zone 4! Coordinator receives boss_status with vip_present=["AccChinh"] -> immediately locks 15/15!
    coord.on_boss_status("w01", &cid, 92, 4, vec![], 15, 15, vec!["AccChinh".into()], &cfg, 2000);
    let plan2 = coord.reconcile(&fleet, &cfg, 2100);
    let locked2 = plan2.directives.values().filter(|d| matches!(d, BossDirective::LockZone { zone_id: 4, .. })).count();
    let standby2 = plan2.directives.values().filter(|d| matches!(d, BossDirective::StandbyReserve { .. })).count();
    assert_eq!(locked2, 15, "must hard-lock 15/15 the instant VIP enters");
    assert_eq!(standby2, 1);

    // Clone w01 dies inside zone 4! Standby w16 (standing in M92 K3) MUST get promoted to LockZone immediately!
    fleet[0].is_die = true;
    let plan3 = coord.reconcile(&fleet, &cfg, 2500);
    assert!(matches!(plan3.directives.get("w16"), Some(BossDirective::LockZone { zone_id: 4, .. })), "standby must replace dead clone <1s");
    assert!(matches!(plan3.directives.get("w01"), Some(BossDirective::StandbyReserve { .. })));

    // 1-click Yield 1 Slot (15s) -> 1 worker gets YieldSlot, 14 remain LockZone!
    let yielded = coord.yield_one_slot(&cid, 15, 3000).unwrap();
    assert!(!yielded.is_empty());
    let plan4 = coord.reconcile(&fleet, &cfg, 3100);
    assert!(matches!(plan4.directives.get(&yielded), Some(BossDirective::YieldSlot { avoid_zone_id: 4, .. })));
    let locked4 = plan4.directives.values().filter(|d| matches!(d, BossDirective::LockZone { zone_id: 4, .. })).count();
    assert_eq!(locked4, 14);
}

#[test]
fn sweep_bitmap_terminates_after_1_pass_and_ttl_prevents_infinite_loop() {
    let mut coord = BossCoordinator::default();
    let mut cfg = AppSettings::default();
    cfg.enabled_presets = vec!["fide".into()];
    cfg.max_sweep_passes = 1;
    cfg.hunt_ttl_sec = 60;

    coord.on_boss_notify("sv2", "spawn", "Fide đại ca 1", "Núi khỉ vàng", 80, -1, "", "raw", &cfg, 1000);
    let hid = coord.build_views(&cfg, 1000).0[0].hunt_id.clone();

    // Mark all 20 zones empty/full -> hunt MUST terminate cleanly (0 infinite loop!)
    for z in 0..20i8 {
        let st = if z == 5 { "full" } else { "empty" };
        coord.on_zone_scan_result(&hid, 80, z, st, vec![], 15, 15, &cfg, 2000 + z as i64 * 100);
    }
    let (hunts, _, _, radar) = coord.build_views(&cfg, 5000);
    assert!(hunts.is_empty(), "hunt must close once all zones are empty/full");
    assert_eq!(radar[0].status, "missed");

    // TTL expiration test
    coord.on_boss_notify("sv2", "spawn", "Fide đại ca 2", "Núi khỉ vàng", 80, -1, "", "raw", &cfg, 30_000);
    assert_eq!(coord.build_views(&cfg, 30_000).0.len(), 1);
    let _ = coord.reconcile(&[], &cfg, 95_000); // >60s elapsed
    assert!(coord.build_views(&cfg, 95_000).0.is_empty(), "hunt must expire at TTL");
}

#[test]
fn multi_phase_boss_holds_zone_during_phase_grace_and_resets_when_next_phase_spawns() {
    let mut coord = BossCoordinator::default();
    let mut cfg = AppSettings::default();
    cfg.enabled_presets = vec!["fide".into()];
    cfg.phase_grace_sec = 15;
    cfg.operation_mode = "fight".into();

    coord.on_boss_notify("sv1", "spawn", "Fide đại ca 1", "Núi khỉ vàng", 80, -1, "", "raw", &cfg, 1000);
    let hid = coord.build_views(&cfg, 1000).0[0].hunt_id.clone();
    coord.on_zone_scan_result(
        &hid, 80, 7, "found",
        vec![BossSighting { char_id: 900, name: "Fide đại ca 1".into(), hp: 1_000_000, max_hp: 1_000_000, x: 300, y: 336 }],
        4, 15, &cfg, 2000,
    );
    let cid = coord.build_views(&cfg, 2000).1[0].camp_id.clone();

    // Fide 1 dies -> enters 15s phase grace (campaign stays alive!)
    coord.on_boss_cleared(&cid, 80, 7, &cfg, 10_000);
    let (_, camps, _, _) = coord.build_views(&cfg, 12_000);
    assert_eq!(camps.len(), 1);
    assert!(camps[0].phase_grace_remaining_sec > 0);

    // Fide 2 spawns at t=15_000 -> clears grace and keeps fighting!
    coord.on_boss_status(
        "w01", &cid, 80, 7,
        vec![BossSighting { char_id: 901, name: "Fide đại ca 2".into(), hp: 2_000_000, max_hp: 2_000_000, x: 300, y: 336 }],
        4, 15, vec![], &cfg, 15_000,
    );
    assert_eq!(coord.build_views(&cfg, 16_000).1[0].phase_grace_remaining_sec, 0);

    // Fide 3 dies -> after 15s grace expires -> campaign closes cleanly!
    coord.on_boss_cleared(&cid, 80, 7, &cfg, 20_000);
    let _ = coord.reconcile(&[], &cfg, 36_000);
    assert!(coord.build_views(&cfg, 36_000).1.is_empty());
}

#[test]
fn pre_camp_splits_maps_and_distinct_zones_converges_0ms_on_spot_and_returns_after_clear() {
    let mut coord = BossCoordinator::default();
    let mut cfg = AppSettings::default();
    cfg.enabled_presets = vec!["tdst_fide".into()];
    cfg.camp_enabled = true;
    cfg.camp_map_ids = vec![79, 82, 83];
    cfg.operation_mode = "lock".into();
    cfg.phase_grace_sec = 0;

    // 6 workers idle at M0 -> MUST split 2-2-2 across M79/M82/M83 with strictly distinct zones per map!
    let mut fleet: Vec<OnlineAccountInfo> = (1..=6)
        .map(|i| make_worker(&format!("w{:02}", i), "sv7", 0, 0, false))
        .collect();
    let plan1 = coord.reconcile(&fleet, &cfg, 1000);

    let mut per_map: std::collections::HashMap<u16, Vec<i8>> = std::collections::HashMap::new();
    for (aid, dir) in &plan1.directives {
        match dir {
            BossDirective::CampZone { map_id, zone_id, avoid_zones, target_names, .. } => {
                assert!(!target_names.is_empty(), "TDST Fide target_names must populate for camp map {}", map_id);
                assert!(!avoid_zones.contains(zone_id), "avoid_zones must exclude own zone for {}", aid);
                assert_eq!(avoid_zones.len(), 1, "each pair on same map must avoid teammate's zone");
                per_map.entry(*map_id).or_default().push(*zone_id);
            }
            other => panic!("expected CampZone for {}, got {:?}", aid, other),
        }
    }
    assert_eq!(per_map.len(), 3);
    for mid in [79u16, 82, 83] {
        let mut zs = per_map[&mid].clone();
        zs.sort_unstable();
        assert_eq!(zs, vec![0, 1], "map M{} must have 2 distinct zones [0, 1]", mid);
    }

    // Move workers into their assigned camp positions
    for w in &mut fleet {
        if let Some(BossDirective::CampZone { map_id, zone_id, .. }) = plan1.directives.get(&w.account_id) {
            w.map_id = *map_id as i32;
            w.zone_id = *zone_id;
        }
    }
    let (_, _, camp_sum, _) = coord.build_views(&cfg, 1500);
    assert_eq!(camp_sum.len(), 3);

    // 0ms visual spot at M82 K1 (NO cmd=93!) -> MUST open campaign immediately & converge ALL 6 workers to M82 K1!
    let spot_out = coord.on_camp_boss_spotted(
        "sv7",
        82,
        1,
        vec![BossSighting { char_id: 777, name: "Số 4".into(), hp: 1_500_000, max_hp: 1_500_000, x: 400, y: 336 }],
        3,
        15,
        &cfg,
        2000,
    );
    assert!(!spot_out.telegram_alerts.is_empty());
    let plan2 = coord.reconcile(&fleet, &cfg, 2100);
    let locked_m82_k1 = plan2
        .directives
        .values()
        .filter(|d| matches!(d, BossDirective::LockZone { map_id: 82, zone_id: 1, .. }))
        .count();
    assert_eq!(locked_m82_k1, 6, "all 6 campers must converge to M82 K1 immediately on 0ms spot");
    let cid = coord.build_views(&cfg, 2100).1[0].camp_id.clone();

    // Boss dies -> campaign closes -> ALL 6 workers automatically return to balanced Pre-Camp!
    coord.on_boss_cleared(&cid, 82, 1, &cfg, 5000);
    let plan3 = coord.reconcile(&fleet, &cfg, 5100);
    let camp_count = plan3
        .directives
        .values()
        .filter(|d| matches!(d, BossDirective::CampZone { .. }))
        .count();
    assert_eq!(camp_count, 6, "all 6 workers must disperse back to Pre-Camp after Boss clears");
}
