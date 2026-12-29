use super::*;
use crate::state::MenuState;
use crate::world::nav_move::teleport_to_capped;
use crate::world::shared::{compute_bounded_step_y, MapGrid};
use std::path::Path;
use std::sync::Arc;

#[test]
fn out_of_bounds_spawn_steps_smoothly_no_200px_leap() {
    let mut st = SessionState::default();
    st.map_id = 66;
    st.map_grid = Some(Arc::new(MapGrid {
        tmw: 70,
        tmh: 22,
        maps: vec![0; 70 * 22],
    }));
    st.tile_types = vec![0; 70 * 22];
    st.cx = 1180;
    st.cy = 672; // Map 66 real spawn > pxh(528)
    let mut out = Vec::new();
    assert!(!teleport_to_capped(&mut st, 1660, 360, false, 48, &mut out));
    assert_eq!((st.cx, st.cy), (1180, 624));
    assert_eq!(out.len(), 1);
}

#[test]
fn teleport_to_steps_at_96px_single_packet_no_burst() {
    let mut st = SessionState::default();
    st.cx = 100;
    st.cy = 300;
    let mut out = Vec::new();
    assert!(!teleport_to(&mut st, 280, 300, false, &mut out));
    assert_eq!(out.len(), 1);
    assert_eq!((st.cx, st.cy), (196, 300));

    out.clear();
    assert!(teleport_to(&mut st, 280, 300, false, &mut out));
    assert_eq!(out.len(), 1);
    assert_eq!((st.cx, st.cy), (280, 300));

    st.reset_point_count = 2;
    out.clear();
    assert!(!teleport_to(&mut st, 450, 300, false, &mut out));
    assert_eq!(out.len(), 1);
    assert_eq!((st.cx, st.cy), (328, 300));
}

#[test]
fn portal_target_and_bounded_step_y_match_floor_first() {
    // Mode 0 ground portal stands cleanly on floor_y=336 (never mid-air 298!)
    assert_eq!(compute_portal_target(0, 260, 24, 336, false, false, 1200, 336, 0), (20, 336));
    assert_eq!(compute_portal_target(0, 260, 24, 336, false, false, 1200, 336, 1), (24, 298));
    assert_eq!(compute_portal_target(0, 260, 24, 336, false, false, 1200, 336, 2), (12, 262));
    assert_eq!(compute_portal_target(1176, 260, 1200, 336, false, false, 1200, 336, 0), (1180, 336));
    assert_eq!(compute_portal_target(1176, 260, 1200, 336, false, false, 1200, 336, 3), (1190, 336));
    // Home offline exit portal on right edge (M21->M0) MUST still hug inner edge (484), not wall (492)!
    assert_eq!(compute_portal_target(480, 288, 504, 336, false, true, 504, 336, 0), (484, 336));
    assert_eq!(compute_portal_target(0, 336, 24, 360, false, false, 1200, 336, 0).1, 336);
    assert_eq!(compute_portal_target(1060, 0, 1108, 24, false, false, 1200, 360, 0).1, 12);
    assert_eq!(compute_portal_target(1060, 0, 1108, 24, false, false, 1200, 360, 1).1, 22);
    assert_eq!(compute_portal_target(1060, 0, 1108, 24, false, false, 1200, 360, 2).1, 2);

    assert_eq!(compute_bounded_step_y(1080, 860, 240, 220, false, false), 860);
    assert_eq!(compute_bounded_step_y(420, 360, 300, 220, false, false), 300);
    assert_eq!(compute_bounded_step_y(420, 100, 50, 220, false, false), 200);
}

#[test]
fn karin_drop_threshold_blocks_pillar_and_tdlt_blinks_instantly() {
    // Under Karin tower pillar (cx=300 far from tx=100) must NOT trigger drop even when cy >= pxh-48
    assert!(!is_at_drop_threshold(300, 696, 100, 696, 720, true));
    assert!(is_at_drop_threshold(120, 696, 100, 696, 720, true));

    // TĐLT active -> 1-packet instant blink across whole map
    let mut st = SessionState::default();
    st.cx = 80;
    st.cy = 336;
    st.item_times.insert(4387, 50_000);
    let mut out = Vec::new();
    assert!(fast_nav_move_to(&mut st, 1180, 336, false, 96, 10_000, &mut out));
    assert_eq!((st.cx, st.cy), (1180, 336));
    assert_eq!(out.len(), 1);

    // Không có TĐLT: luôn đi bộ/lướt BFS từng bước <= 96px (cấm nhảy vọt cả map gây RESET_POINT kẹt map)!
    let mut st2 = SessionState::default();
    st2.map_id = 68;
    st2.cx = 80;
    st2.cy = 336;
    let mut out2 = Vec::new();
    assert!(!fast_nav_move_to(&mut st2, 1180, 336, false, 116, 10_000, &mut out2));
    assert_eq!(st2.cx, 176);
    assert_eq!(out2.len(), 1);
    st2.cx = 80;
    st2.reset_point_count = 1;
    out2.clear();
    assert!(!fast_nav_move_to(&mut st2, 1180, 336, false, 64, 10_000, &mut out2));
    assert_eq!(st2.cx, 144);
    assert_eq!(out2.len(), 1);
}

#[test]
fn missing_dynamic_npc_penalizes_fast_and_multistep_menu_advances() {
    let graph = MapGraph::nro_default();
    let world = SharedWorld::load(Path::new("."));
    let mut st = SessionState::default();
    st.map_id = 27;
    st.gender = 0;
    st.task.task_id = 32;
    st.map_entered_ms = 1000;
    st.npcs.clear(); // Calick 38 absent on map 27

    let mut nav = Navigator::default();
    nav.goto(102, 27);
    let _ = nav.tick(&mut st, &graph, &world, 2000); // >950ms since map_entered_ms -> penalize (27,102) immediately!
    assert!(nav.penalties.contains_key(&(27, 102)));

    // Multi-step menu 48 -> 50 (NPC 20): step 0 picks "Di chuyển", step 1 picks "Thánh địa Kaio"
    let mut st2 = SessionState::default();
    st2.map_id = 48;
    st2.map_entered_ms = 1000;
    st2.menu = Some(MenuState {
        npc_id: 20,
        chat: String::new(),
        options: vec!["Nói chuyện".into(), "Học võ".into(), "Nhiệm vụ".into(), "Di chuyển".into()],
        sub_options: Vec::new(),
        is_magic_tree: false,
        use_cmd22: false,
    });
    let mut nav2 = Navigator::default();
    nav2.goto(50, 48);
    let pkts1 = nav2.tick(&mut st2, &graph, &world, 2000);
    assert_eq!(pkts1.len(), 1);
    assert_eq!(nav2.npc_menu_step, 1);

    st2.menu = Some(MenuState {
        npc_id: 20,
        chat: String::new(),
        options: vec!["Về thần điện".into(), "Thánh địa Kaio".into()],
        sub_options: Vec::new(),
        is_magic_tree: false,
        use_cmd22: false,
    });
    let pkts2 = nav2.tick(&mut st2, &graph, &world, 2400);
    assert_eq!(pkts2.len(), 1);
    assert_eq!(nav2.npc_menu_step, 2);
}

#[test]
fn all_catalog_maps_reachable_from_earth_home_and_capsule_beats_spaceship() {
    let graph = MapGraph::nro_default();
    let pen = HashMap::new();
    let reachable_targets: &[u16] = &[
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
        24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 42, 43, 44,
        45, 46, 47, 48, 50, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62,
        63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 79, 80, 81, 82, 83,
        84, 92, 93, 94, 96, 97, 98, 99, 100, 102, 103, 104, 105, 106, 107, 108, 109, 110,
        111, 113, 122, 123, 124, 126, 127, 129, 131, 132, 133, 139, 140, 141, 142, 143,
        147, 148, 149, 151, 152, 153, 154, 155, 156, 157, 158, 159, 165, 166, 173, 174, 175, 181,
    ];
    for &m in reachable_targets {
        let p = graph.find_path_with_task(21, m, 0, 35, &pen, 1000);
        assert!(p.is_some(), "map {} must be reachable from Earth Home 21", m);
    }
    assert!(graph.find_path_with_task(39, 21, 0, 35, &pen, 1000).is_some());
    assert!(graph.find_path_with_task(21, 39, 0, 35, &pen, 1000).is_none());
    assert_eq!(graph.find_path_with_task(113, 52, 0, 35, &pen, 1000).unwrap()[0].npc_id, 22);
    // NRD escape 85..91 -> Home 21+planet
    for m in 85..=91 {
        let p = graph.find_path_with_task(m, 22, 1, 35, &pen, 1000).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].to_map, 22);
    }
    // Capsule jumping from 24 -> 26 (cost 15) must beat spaceship 24 -> 26 (cost 35)!
    let mut maps = vec![String::new(); 182];
    maps[26] = "Trạm tàu vũ trụ".into();
    let entries = vec![("Trạm tàu vũ trụ".into(), "Xayda".into())];
    let walk = graph.find_path_with_task(24, 19, 0, 35, &pen, 1000).unwrap();
    let wcost = route_cost(&walk);
    let pick = crate::world::capsule::select_best_capsule_index_with_cost(
        &entries, &maps, 0, 35, 24, 19, walk.len(), wcost, &graph, &pen, 1000,
    );
    assert_eq!(pick, Some((0, 26)));
    // 100 -> 102 inside Future must NEVER capsule out to Earth 27 (60s Calick flight)
    maps[27] = "Rừng Bamboo".into();
    let f_entries = vec![("Rừng Bamboo".into(), "Trái đất".into())];
    let f_walk = graph.find_path_with_task(100, 102, 0, 35, &pen, 1000).unwrap();
    let f_pick = crate::world::capsule::select_best_capsule_index_with_cost(
        &f_entries, &maps, 0, 35, 100, 102, f_walk.len(), route_cost(&f_walk), &graph, &pen, 1000,
    );
    assert_eq!(f_pick, None);
    // 153 -> 156 must NOT blindly fallback to index 0 (Boss NPC 47 collision)
    let e156 = graph.find_path_with_task(153, 156, 0, 35, &pen, 1000).unwrap();
    assert_eq!(e156[0].fallback_for_step(0), -1);
}

#[test]
fn buried_under_floor_climbs_purely_vertically_first() {
    let mut st = SessionState::default();
    st.map_id = 47;
    let w = 20usize;
    let h = 20usize;
    let mut tiles = vec![0i32; w * h];
    // Real solid ground from row 10 downwards (T_TOP | T_SOLIDGROUND on surface, T_SOLIDGROUND below)
    for x in 0..w {
        tiles[10 * w + x] = 2 | 4096;
        for y in 11..h {
            tiles[y * w + x] = 4096;
        }
    }
    st.map_grid = Some(Arc::new(MapGrid { tmw: w as u16, tmh: h as u16, maps: vec![0; w * h] }));
    st.tile_types = tiles;
    st.cx = 120;
    st.cy = 384; // Buried well below floor y=240
    let mut out = Vec::new();
    assert!(!teleport_to_capped(&mut st, 400, 240, false, 84, &mut out));
    assert_eq!(st.cx, 120, "must climb purely vertically before moving horizontally");
    assert_eq!(st.cy, 300);
    assert_eq!(out.len(), 1);
}

#[test]
fn in_world_map_template_load_does_not_drop_has_entered_world() {
    let mut st = SessionState::default();
    st.phase = crate::state::ScreenPhase::InWorld;
    st.char_name = "TestChar".into();
    st.is_loading_map = true;
    assert!(st.has_entered_world(), "map-load must not look like initial login screen");
    assert!(!st.in_world(), "tick/combat still waits for map template finish");
    st.is_loading_map = false;
    assert!(st.in_world());
}

#[test]
fn side_portal_ceiling_y24_snaps_to_floor_via_instant_burst_then_falls_back_to_bfs() {
    let graph = MapGraph::nro_default();
    let world = SharedWorld::load(Path::new("."));
    let mut st = SessionState::default();
    st.map_id = 27;
    st.gender = 1;
    st.map_entered_ms = 1000;
    let w = 75usize;
    let h = 18usize;
    let mut tiles = vec![0i32; w * h];
    for x in 0..w {
        tiles[14 * w + x] = 2; // T_TOP floor at y=336
    }
    st.map_grid = Some(Arc::new(MapGrid { tmw: w as u16, tmh: h as u16, maps: vec![0; w * h] }));
    st.tile_types = tiles;
    st.waypoints.push(crate::state::Waypoint {
        min_x: 1752,
        min_y: 0,
        max_x: 1800,
        max_y: 336,
        is_enter: false,
        is_offline: false,
        name: "Rừng dương xỉ".into(),
    });
    st.cx = 80;
    st.cy = 336; // Across entire 1800px map, NO TĐLT!

    let mut nav = Navigator::default();
    nav.goto(28, 27);
    let pkts1 = nav.tick(&mut st, &graph, &world, 2000);
    // Attempt 1 (no TĐLT, dist > 50px): 3-shot char_move + request_change_map (-23) in ONE tick!
    let moves1: Vec<_> = pkts1.iter().filter(|p| p.cmd == -7).collect();
    assert_eq!(moves1.len(), 3, "no-TĐLT cross-map portal tele must send 3-shot settle");
    assert!(pkts1.iter().any(|p| p.cmd == -23), "must immediately send request_change_map (-23)");
    assert_eq!((st.cx, st.cy), (1756, 336), "must land grounded at inner edge (1756, 336)");
    assert_eq!(nav.portal_instant_tries, 1);

    // Simulate server rejecting both instant tries -> degrades cleanly to bounded BFS without stalling!
    let pkts2 = nav.tick(&mut st, &graph, &world, 2900);
    assert!(pkts2.iter().any(|p| p.cmd == -23), "2nd instant try probes alternate mode");
    assert_eq!(nav.portal_instant_tries, 2);

    // Pull player back to left side -> 3rd tick MUST use bounded BFS (1 move <= 96px, no -23 yet)
    st.cx = 80;
    st.cy = 24;
    let pkts3 = nav.tick(&mut st, &graph, &world, 3800);
    assert_eq!(pkts3.iter().filter(|p| p.cmd == -7).count(), 1, "after 2 instant tries, must fall back to 1-hop BFS");
    assert!(pkts3.iter().all(|p| p.cmd != -23), "fallback BFS must not fire -23 from x=80");
}

#[test]
fn instant_portal_tdlt_uses_1_packet_and_npc_3shot_opens_menu_despite_rp_settle() {
    let graph = MapGraph::nro_default();
    let world = SharedWorld::load(Path::new("."));

    // 1. TĐLT active -> 1-packet char_move + -23 (no 3-shot needed)
    let mut st = SessionState::default();
    st.map_id = 5;
    st.gender = 0;
    st.map_entered_ms = 1000;
    st.can_auto_play = true;
    st.cx = 1668;
    st.cy = 288;
    st.waypoints.push(crate::state::Waypoint {
        min_x: 0,
        min_y: 264,
        max_x: 24,
        max_y: 288,
        is_enter: false,
        is_offline: false,
        name: "Rừng xương".into(),
    });
    let mut nav = Navigator::default();
    nav.goto(4, 5);
    let pkts = nav.tick(&mut st, &graph, &world, 1500);
    assert_eq!(pkts.iter().filter(|p| p.cmd == -7).count(), 1, "TĐLT portal tele must send exactly 1 char_move");
    assert!(pkts.iter().any(|p| p.cmd == -23));
    assert_eq!((st.cx, st.cy), (20, 288));

    // 2. NPC 3-shot (no TĐLT) from 500px away sends 3-shot + open_menu(10) in same tick,
    //    and menu confirmation works even within 350ms of benign RP from packet 1!
    let mut st2 = SessionState::default();
    st2.map_id = 24;
    st2.gender = 0;
    st2.map_entered_ms = 1000;
    st2.cx = 100;
    st2.cy = 336;
    st2.npcs.push(crate::state::NpcState { template_id: 10, x: 516, y: 336, status: 1 });
    let mut nav2 = Navigator::default();
    nav2.goto(25, 24);
    // Repeated goto(25, 24) during settle MUST NOT clear state!
    nav2.goto(25, 24);
    let p_npc = nav2.tick(&mut st2, &graph, &world, 1600);
    assert_eq!(p_npc.iter().filter(|p| p.cmd == -7).count(), 3, "no-TĐLT far NPC must 3-shot tele");
    assert!(p_npc.iter().any(|p| p.cmd == 33), "must open NPC menu in same tick");
    assert_eq!(st2.cx, 516);

    // Server returns benign RP at t=1700 AND menu at t=1750 -> tick at t=1900 (<350ms after RP) MUST confirm menu!
    st2.last_reset_point_ms = 1700;
    st2.menu = Some(MenuState {
        npc_id: 10,
        chat: String::new(),
        options: vec!["Đến\nNamếc".into(), "Đến\nXayda".into(), "Siêu thị".into()],
        sub_options: Vec::new(),
        is_magic_tree: false,
        use_cmd22: false,
    });
    let p_confirm = nav2.tick(&mut st2, &graph, &world, 1900);
    assert!(p_confirm.iter().any(|p| p.cmd == 32), "open NPC menu must not be blocked by benign 3-shot RP settle");

    // 3. Exiting home offline map M21 -> M0 (wp.is_enter=false, wp.is_offline=true) MUST send cmd=-23 (Char.cs:2443)
    //    and hug inner edge x=484 (not wall x=492)!
    let mut st3 = SessionState::default();
    st3.map_id = 21;
    st3.gender = 0;
    st3.map_entered_ms = 1000;
    st3.cx = 444;
    st3.cy = 336;
    st3.map_grid = Some(Arc::new(MapGrid { tmw: 21, tmh: 16, maps: vec![0; 21 * 16] }));
    st3.tile_types = vec![0; 21 * 16];
    for x in 0..21usize {
        st3.tile_types[14 * 21 + x] = 2; // floor at y=336
    }
    st3.waypoints.push(crate::state::Waypoint {
        min_x: 480,
        min_y: 288,
        max_x: 504,
        max_y: 336,
        is_enter: false,
        is_offline: true,
        name: "Làng Aru".into(),
    });
    let mut nav3 = Navigator::default();
    nav3.goto(0, 21);
    let p_home = nav3.tick(&mut st3, &graph, &world, 1500);
    assert_eq!((st3.cx, st3.cy), (484, 336), "M21->M0 must target inner right edge 484, not wall 492");
    assert!(p_home.iter().any(|p| p.cmd == -23), "M21->M0 online exit must send request_change_map (-23)");
    assert!(!p_home.iter().any(|p| p.cmd == -33), "M21->M0 must NOT send get_map_offline (-33) on try 1");
}

#[test]
fn instant_portal_on_cliff_map_never_lands_underground_and_fsm_rescues_buried() {
    use crate::bot::boss_fsm::BotFsm;
    use crate::bot::profile::BossBotProfile;
    use crate::world::ground_guard::is_buried_underground;
    use crate::world::pathfind::T_SOLIDGROUND;
    use crate::world::shared::T_TOP;

    // Cliff map (Map 19): left valley gy=12 (y=288), right cliff gy=9 (y=216) with solid earth gy=10..15!
    let (tmw, tmh) = (40usize, 16usize);
    let mut types = vec![0i32; tmw * tmh];
    for gx in 0..tmw {
        let floor_gy = if gx < 20 { 12 } else { 9 };
        types[floor_gy * tmw + gx] = T_TOP | T_SOLIDGROUND;
        for gy in (floor_gy + 1)..tmh {
            types[gy * tmw + gx] = T_SOLIDGROUND;
        }
    }
    let grid = Arc::new(MapGrid { tmw: tmw as u16, tmh: tmh as u16, maps: vec![0; tmw * tmh] });

    // Instant 3-shot targeting buried y=288 inside right cliff (x=900) MUST lift onto walkable surface y=216!
    let mut st = SessionState::default();
    st.map_id = 19;
    st.cx = 80;
    st.cy = 288;
    st.map_grid = Some(grid.clone());
    st.tile_types = types.clone();
    let mut out = Vec::new();
    assert!(instant_tele_burst(&mut st, 900, 288, false, 5_000, &mut out));
    assert_eq!((st.cx, st.cy), (900, 216), "instant tele must clamp cliff destination to walkable surface 216");
    assert!(!is_buried_underground(&grid, &types, 19, st.cx, st.cy));
    assert_eq!(out.iter().filter(|p| p.cmd == -7).count(), 3, "no-TĐLT cliff instant tele sends exact 3-shot");

    // Global BotFsm watchdog rescues character if knockback/spawn puts them underground
    st.phase = crate::state::ScreenPhase::InWorld;
    st.char_name = "CliffTest".into();
    st.hp = 10_000;
    st.hp_max = 10_000;
    st.cx = 700;
    st.cy = 340; // Buried inside cliff solid earth!
    assert!(is_buried_underground(&grid, &types, 19, st.cx, st.cy));

    let world = SharedWorld::load(Path::new("."));
    let graph = Arc::new(MapGraph::nro_default());
    let mut fsm = BotFsm::new(BossBotProfile::default());
    out.clear();
    fsm.tick(&mut st, &world, &graph, 6_000, &mut out);
    assert_eq!(fsm.state_name, "GroundRecover");
    assert!(st.cy < 340, "GroundRecover must climb vertically upward out of solid earth");
}

#[test]
fn cui_nv_kuku_picks_dong_y_and_step_npc_clears_stale_menu() {
    let graph = MapGraph::nro_default();
    let world = SharedWorld::load(Path::new("."));
    let pen = HashMap::new();

    // 1. NV Kuku (task_id=23, no Cold): Cui returns ["Đồng ý", "Từ chối", "Đến chỗ\nKuku\n5 ngọc"]
    let route = graph.find_path_with_task(19, 68, 2, 23, &pen, 1000).expect("19->68 path");
    assert_eq!(route[0].npc_id, 12);
    assert_eq!(route[0].fallback_for_step(0), -1, "must NEVER fallback to index 1 (Tu choi)");

    let mut st = SessionState::default();
    st.map_id = 19;
    st.gender = 2;
    st.task.task_id = 23;
    st.cx = 300;
    st.cy = 336;
    st.npcs.push(crate::state::NpcState {
        template_id: 12,
        x: 300,
        y: 336,
        status: 1,
    });
    // Seed a STALE menu from Santa (npc_id = 39) — step_npc MUST clear it and open Cui (12)!
    st.menu = Some(crate::state::MenuState {
        npc_id: 39,
        chat: String::new(),
        options: vec!["Cửa hàng".into(), "Nhập mã".into()],
        sub_options: Vec::new(),
        is_magic_tree: false,
        use_cmd22: false,
    });
    let mut nav = Navigator::default();
    nav.goto(68, 19);
    let pkts1 = nav.tick(&mut st, &graph, &world, 1000);
    assert!(
        pkts1.iter().any(|p| p.cmd == 33),
        "must clear stale npc=39 menu and open Cui (cmd 33), got {:?}",
        pkts1.iter().map(|p| p.cmd).collect::<Vec<_>>()
    );
    assert!(!pkts1.iter().any(|p| p.cmd == 32), "must NEVER confirm stale npc=39 menu");

    // Now Cui (12) replies with NV Kuku menu -> must pick index 0 ("Đồng ý")!
    st.menu = Some(crate::state::MenuState {
        npc_id: 12,
        chat: String::new(),
        options: vec!["Đồng ý".into(), "Từ chối".into(), "Đến chỗ\nKuku\n5 ngọc".into()],
        sub_options: Vec::new(),
        is_magic_tree: false,
        use_cmd22: false,
    });
    let pkts2 = nav.tick(&mut st, &graph, &world, 2000);
    let confirm = pkts2.iter().find(|p| p.cmd == 32).expect("confirm Cui menu");
    // cmd 32 payload = [npc_id: i16 BE (2 bytes), select: i8 (1 byte)]
    assert_eq!(confirm.data, vec![0, 12, 0], "must pick index 0 (Dong y), NOT index 1 (Tu choi) or 2 (5 ngoc)");
}
