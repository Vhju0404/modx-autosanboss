use super::*;
use crate::world::shared::MapGrid;

#[test]
fn relay_map_template_never_serves_stale_previous_map_grid() {
    let world = SharedWorld::empty();
    let grid_m20 = world.store_map_grid(20, 70, 21, vec![9u8; 70 * 21]);

    let mut st = SessionState::default();
    st.map_id = 20;
    st.map_grid = Some(grid_m20);
    // Simulate crossing M20 -> M19: M19 cmd=-24 arrived and nro-swarm is awaiting M19 sub=10.
    st.is_loading_map = true;
    st.pending_map_id = 19;
    st.pending_map_info_raw = Some(vec![1, 2, 3]);

    assert!(
        resolve_relay_map_grid(Some(19), &world, &st).is_none(),
        "must NEVER return M20's stale grid when client requests M19!"
    );
    assert!(
        resolve_relay_map_grid(None, &world, &st).is_none(),
        "must NEVER return stale grid while loading next map!"
    );

    // Once TeaMobi returns M19 and stores it in SharedWorld, resolve returns exact M19 (52x21).
    let grid_m19 = world.store_map_grid(19, 52, 21, vec![2u8; 52 * 21]);
    st.map_id = 19;
    st.map_grid = Some(Arc::new(MapGrid { tmw: 52, tmh: 21, maps: vec![2u8; 52 * 21] }));
    st.is_loading_map = false;
    st.pending_map_info_raw = None;
    let got = resolve_relay_map_grid(Some(19), &world, &st).expect("M19 cached");
    assert_eq!((got.tmw, got.tmh), (grid_m19.tmw, grid_m19.tmh));
}
