//! Anti-underground floor physics & recovery guard (ported 1-to-1 from `Auto Up Zin`).
//! Prevents characters from clipping under `T_TOP` floor crusts on sloped/cliff/Boss maps
//! (e.g. Map 19/27/28/29/37/38/63/65/66/71/73/79..83) and immediately climbs back onto valid
//! surface `T_TOP` if server `RESET_POINT`/knockback puts `cy` underground.

use crate::proto::codec::Packet;
use crate::proto::tx;
use crate::state::SessionState;
use crate::world::pathfind::{T_BOTTOM, T_DIE, T_LEFT, T_RIGHT, T_SOLIDGROUND};
use crate::world::shared::{is_air_map, MapGrid, TILE_SIZE, T_TOP};

/// True underground solid dirt/abyss tiles only (excludes single-side `T_LEFT` / `T_RIGHT` hill edges).
const BURIED_SOLID_MASK: i32 = T_SOLIDGROUND | T_BOTTOM | T_DIE;
/// Double-sided wall/rock fill (`0x0c` = `T_LEFT | T_RIGHT`, e.g. `0xe` underground earth blocks on Map 6).
const BOTH_SIDES_WALL_MASK: i32 = T_LEFT | T_RIGHT;
const RECOVER_CLIMB_STEP_PX: i16 = 48;

fn tile_at_grid(grid: &MapGrid, types: &[i32], gx: i32, gy: i32) -> i32 {
    if gx < 0 || gy < 0 || gx >= grid.tmw as i32 || gy >= grid.tmh as i32 {
        return 0;
    }
    types.get((gy as usize) * (grid.tmw as usize) + (gx as usize)).copied().unwrap_or(0)
}

fn is_walkable_top_cell(grid: &MapGrid, types: &[i32], gx: i32, gy: i32) -> bool {
    // Row 0 is sky ceiling; row `tmh - 1` is ALWAYS TeaMobi's bottom abyss rim (`0x200e`/`0xe`), NEVER walkable.
    if gy <= 0 || gy >= grid.tmh as i32 - 1 {
        return false;
    }
    let here = tile_at_grid(grid, types, gx, gy);
    if (here & T_TOP) == 0 {
        return false;
    }
    let above = tile_at_grid(grid, types, gx, gy - 1);
    if (above & BURIED_SOLID_MASK) != 0 {
        return false;
    }
    // Interior solid earth/rock fill (`0xe = T_TOP|T_LEFT|T_RIGHT` stacked vertically on Map 6, etc.)
    // is underground rock, NOT a walkable floor; preserve border portal sills (`gx == 0 || gx == tmw - 1`)
    // and isolated 1-tile floating stepping stones (`above == 0 && below == 0`).
    let is_interior = gx > 0 && gx < grid.tmw as i32 - 1;
    if is_interior && (here & BOTH_SIDES_WALL_MASK) == BOTH_SIDES_WALL_MASK {
        let below = tile_at_grid(grid, types, gx, gy + 1);
        let stacked_above = (above & BOTH_SIDES_WALL_MASK) == BOTH_SIDES_WALL_MASK;
        let stacked_below = (below & BURIED_SOLID_MASK) != 0
            || (below & BOTH_SIDES_WALL_MASK) == BOTH_SIDES_WALL_MASK;
        if stacked_above || stacked_below {
            return false;
        }
    }
    true
}

/// Top-down highest valid walkable `T_TOP` surface floor pixel Y in column `x`.
pub fn highest_surface_y(grid: &MapGrid, types: &[i32], x: i16) -> Option<i16> {
    if grid.tmw == 0 || grid.tmh < 2 || types.len() < (grid.tmw as usize) * (grid.tmh as usize) {
        return None;
    }
    let gx = ((x as i32) / (TILE_SIZE as i32)).clamp(0, grid.tmw as i32 - 1);
    for gy in 1..(grid.tmh as i32) {
        if is_walkable_top_cell(grid, types, gx, gy) {
            return Some((gy as i16) * TILE_SIZE);
        }
    }
    None
}

/// Bottom-most valid walkable `T_TOP` surface floor pixel Y in column `x`.
pub fn lowest_walkable_floor_y(grid: &MapGrid, types: &[i32], x: i16) -> Option<i16> {
    if grid.tmw == 0 || grid.tmh < 2 || types.len() < (grid.tmw as usize) * (grid.tmh as usize) {
        return None;
    }
    let gx = ((x as i32) / (TILE_SIZE as i32)).clamp(0, grid.tmw as i32 - 1);
    for gy in (1..(grid.tmh as i32)).rev() {
        if is_walkable_top_cell(grid, types, gx, gy) {
            return Some((gy as i16) * TILE_SIZE);
        }
    }
    None
}

/// Find nearest valid walkable `T_TOP` floor pixel Y at column `x` relative to `ref_y`.
/// If `ref_y` is already below all valid floors in `x`, returns the lowest valid floor ABOVE `ref_y`.
pub fn find_walkable_floor_y(grid: &MapGrid, types: &[i32], x: i16, ref_y: i16) -> Option<i16> {
    if grid.tmw == 0 || grid.tmh < 2 || types.len() < (grid.tmw as usize) * (grid.tmh as usize) {
        return None;
    }
    let gx = ((x as i32) / (TILE_SIZE as i32)).clamp(0, grid.tmw as i32 - 1);
    let mut best_below: Option<i16> = None;
    let mut best_above: Option<i16> = None;
    for gy in 1..(grid.tmh as i32) {
        if !is_walkable_top_cell(grid, types, gx, gy) {
            continue;
        }
        let fy = (gy as i16) * TILE_SIZE;
        if fy >= ref_y - 4 {
            if best_below.is_none() {
                best_below = Some(fy);
            }
        } else {
            best_above = Some(fy);
        }
    }
    best_below.or(best_above)
}

/// Find nearest safe `(x, floor_y)` when column `x` itself has no walkable surface (solid cliff column).
pub fn find_nearest_safe_surface(grid: &MapGrid, types: &[i32], x: i16, ref_y: i16) -> Option<(i16, i16)> {
    let max_w = (grid.pxw() - TILE_SIZE).max(TILE_SIZE);
    let cx = x.clamp(TILE_SIZE, max_w);
    if let Some(fy) = find_walkable_floor_y(grid, types, cx, ref_y) {
        return Some((cx, fy));
    }
    let gx = ((cx as i32) / (TILE_SIZE as i32)).clamp(0, (grid.tmw as i32 - 1).max(0));
    for dx in 1i32..=8 {
        for nx_g in [gx - dx, gx + dx] {
            if nx_g < 0 || nx_g >= grid.tmw as i32 {
                continue;
            }
            let nx = ((nx_g as i16) * TILE_SIZE + 12).clamp(TILE_SIZE, max_w);
            if let Some(fy) = find_walkable_floor_y(grid, types, nx, ref_y) {
                return Some((nx, fy));
            }
        }
    }
    None
}

/// True when `(x, y)` on a non-air map is trapped underground (inside solid earth/wall,
/// sunk below the lowest walkable `T_TOP` crust in column `x`, or fallen into the bottom border).
pub fn is_buried_underground(grid: &MapGrid, types: &[i32], map_id: u16, x: i16, y: i16) -> bool {
    if is_air_map(map_id) || grid.tmw == 0 || grid.tmh < 2 {
        return false;
    }
    if types.len() < (grid.tmw as usize) * (grid.tmh as usize) {
        return false;
    }
    let pxh = grid.pxh();
    if y >= pxh - 8 {
        return true;
    }
    let gx = ((x as i32) / (TILE_SIZE as i32)).clamp(0, grid.tmw as i32 - 1);
    let gy_body = (((y as i32) - 1).max(0) / (TILE_SIZE as i32)).clamp(0, grid.tmh as i32 - 1);
    if (tile_at_grid(grid, types, gx, gy_body) & BURIED_SOLID_MASK) != 0 {
        return true;
    }
    if let Some(lowest_floor) = lowest_walkable_floor_y(grid, types, x) {
        if y > lowest_floor + 18 {
            return true;
        }
    }
    false
}

/// Clamp an instant teleport destination `(next_x, raw_y)` so 1-shot/3-shot blinks NEVER land underground.
/// Unlike `clamp_safe_move_y`, skips the midpoint hill check because instant teleports jump over intervening hills.
pub fn clamp_safe_dest_y(
    grid: &MapGrid,
    types: &[i32],
    map_id: u16,
    next_x: i16,
    raw_y: i16,
) -> i16 {
    let max_h = (grid.pxh() - 2).max(TILE_SIZE);
    let mut y = raw_y.clamp(2, max_h);
    if is_air_map(map_id) || grid.tmw == 0 || grid.tmh < 2 {
        return y;
    }
    if types.len() < (grid.tmw as usize) * (grid.tmh as usize) {
        return y;
    }
    if is_buried_underground(grid, types, map_id, next_x, y) {
        if let Some(fy) = find_walkable_floor_y(grid, types, next_x, y)
            .or_else(|| highest_surface_y(grid, types, next_x))
        {
            y = fy.clamp(2, max_h);
        }
    }
    y
}

/// Clamp a step-by-step movement target `(next_x, raw_y)` so horizontal steps never clip underneath
/// a cliff or sink below the valid floor crust.
pub fn clamp_safe_move_y(
    grid: &MapGrid,
    types: &[i32],
    map_id: u16,
    cur_x: i16,
    cur_y: i16,
    next_x: i16,
    raw_y: i16,
) -> i16 {
    let max_h = (grid.pxh() - 2).max(TILE_SIZE);
    let mut y = raw_y.clamp(2, max_h);
    if is_air_map(map_id) || grid.tmw == 0 || grid.tmh < 2 {
        return y;
    }
    if types.len() < (grid.tmw as usize) * (grid.tmh as usize) {
        return y;
    }
    if is_buried_underground(grid, types, map_id, next_x, y) {
        if let Some(fy) = find_walkable_floor_y(grid, types, next_x, cur_y.min(y))
            .or_else(|| highest_surface_y(grid, types, next_x))
        {
            y = fy.clamp(2, max_h);
        }
    }
    if (next_x - cur_x).abs() >= 16 {
        let mid_x = ((cur_x as i32 + next_x as i32) / 2) as i16;
        if is_buried_underground(grid, types, map_id, mid_x, y) {
            if let Some(mid_fy) = highest_surface_y(grid, types, mid_x) {
                if mid_fy < y {
                    y = mid_fy.clamp(2, max_h);
                }
            }
        }
    }
    y
}

/// Global underground watchdog: if the character is currently buried below valid floor on a non-air map,
/// climb vertically in bounded `<= 48px` steps cleanly back onto valid `T_TOP` surface before other actions run.
pub fn try_recover_underground(
    st: &mut SessionState,
    now_ms: i64,
    last_recover_ms: &mut i64,
    out: &mut Vec<Packet>,
) -> Option<String> {
    if st.is_loading_map || st.hp <= 0 || is_air_map(st.map_id) {
        return None;
    }
    let grid = st.map_grid.as_ref()?;
    if !is_buried_underground(grid, &st.tile_types, st.map_id, st.cx, st.cy) {
        return None;
    }
    if st.last_reset_point_ms > 0 && now_ms - st.last_reset_point_ms < 2_500 {
        return None;
    }
    if now_ms - *last_recover_ms < 200 {
        return Some("Đang kéo nhân vật lên mặt đất...".into());
    }
    *last_recover_ms = now_ms;

    let max_w = (grid.pxw() - 2).max(TILE_SIZE);
    let max_h = (grid.pxh() - 2).max(TILE_SIZE);
    let (target_x, target_y) = find_nearest_safe_surface(grid, &st.tile_types, st.cx, st.cy)
        .unwrap_or((st.cx.clamp(2, max_w), (st.cy - RECOVER_CLIMB_STEP_PX).max(TILE_SIZE)));

    let (nx, ny) = if st.cy > target_y {
        let step_y = (st.cy - RECOVER_CLIMB_STEP_PX).max(target_y).clamp(2, max_h);
        (st.cx.clamp(2, max_w), step_y)
    } else {
        let step_x = target_x.clamp(st.cx.saturating_sub(48), st.cx.saturating_add(48)).clamp(2, max_w);
        (step_x, target_y.clamp(2, max_h))
    };

    st.cdir = if nx >= st.cx { 1 } else { -1 };
    st.cx = nx;
    st.cy = ny;
    st.cx_send = nx;
    st.cy_send = ny;
    out.push(tx::char_move(true, nx, Some(ny)));
    Some(format!("Thoát kẹt lòng đất -> ({},{})", nx, ny))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_cliff_map() -> (MapGrid, Vec<i32>) {
        let (tmw, tmh) = (20u16, 16u16);
        let mut types = vec![0i32; (tmw as usize) * (tmh as usize)];
        for gx in 0..tmw as usize {
            let floor_gy = if gx < 10 { 12 } else { 9 };
            types[floor_gy * (tmw as usize) + gx] = T_TOP;
            for gy in (floor_gy + 1)..(tmh as usize) {
                types[gy * (tmw as usize) + gx] = T_SOLIDGROUND;
            }
        }
        (MapGrid { tmw, tmh, maps: vec![0; (tmw as usize) * (tmh as usize)] }, types)
    }

    #[test]
    fn valley_to_cliff_and_instant_dest_never_clip_underground() {
        let (grid, types) = make_cliff_map();
        assert_eq!(clamp_safe_move_y(&grid, &types, 19, 220, 288, 260, 288), 216);
        assert_eq!(clamp_safe_dest_y(&grid, &types, 19, 260, 288), 216);
        assert!(!is_buried_underground(&grid, &types, 19, 260, 216));
    }

    #[test]
    fn underground_position_climbs_cleanly_to_surface() {
        let (grid, types) = make_cliff_map();
        let mut st = SessionState::default();
        st.map_id = 19;
        st.hp = 1000;
        st.cx = 260;
        st.cy = 360;
        st.map_grid = Some(std::sync::Arc::new(grid.clone()));
        st.tile_types = types.clone();
        assert!(is_buried_underground(&grid, &types, 19, st.cx, st.cy));

        let mut out = Vec::new();
        let mut last_ms = 0i64;
        for step in 0..3 {
            assert!(try_recover_underground(&mut st, 1000 + step * 250, &mut last_ms, &mut out).is_some());
        }
        assert_eq!(st.cy, 216);
        assert!(!is_buried_underground(&grid, &types, 19, st.cx, st.cy));
        assert!(try_recover_underground(&mut st, 2000, &mut last_ms, &mut out).is_none());
    }

    #[test]
    fn hill_edges_air_maps_and_multi_tier_not_falsely_flagged() {
        let (grid, mut types) = make_cliff_map();
        types[11 * (grid.tmw as usize) + 9] = crate::world::pathfind::T_LEFT | crate::world::pathfind::T_RIGHT;
        assert!(!is_buried_underground(&grid, &types, 37, 224, 288));
        for gx in 2..6usize {
            types[6 * (grid.tmw as usize) + gx] = T_TOP;
        }
        assert!(!is_buried_underground(&grid, &types, 19, 80, 288));
        assert!(!is_buried_underground(&grid, &types, 19, 80, 200));
        assert!(is_buried_underground(&grid, &types, 19, 80, 320));
        assert!(!is_buried_underground(&grid, &types, 45, 80, 360));
        assert!(!is_buried_underground(&grid, &types, 46, 80, 360));
    }

    #[test]
    fn real_teamobi_bottom_rim_and_map6_underground_rock_never_blind_guard() {
        // Real SV3 Map 19 (52x21): r15(y=360)=0x2, r16..r19=0x0 (empty underground!), r20(y=480)=0x200e rim,
        // and left portal doorway at gx=0 has r0..13=0x200e, r14=0x0 (open), r15..20=0x200e.
        let (tmw, tmh) = (52usize, 21usize);
        let mut types = vec![0i32; tmw * tmh];
        for gy in 0..tmh {
            if gy != 14 {
                types[gy * tmw] = 0x200e;
            }
        }
        for gx in 1..tmw {
            types[15 * tmw + gx] = T_TOP;
            types[20 * tmw + gx] = 0x200e;
        }
        let grid = MapGrid { tmw: tmw as u16, tmh: tmh as u16, maps: vec![0; tmw * tmh] };

        assert_eq!(lowest_walkable_floor_y(&grid, &types, 60), Some(360), "must ignore bottom rim r20(480)");
        assert_eq!(find_walkable_floor_y(&grid, &types, 60, 420), Some(360), "buried ref_y=420 must lift up to 360");
        assert!(is_buried_underground(&grid, &types, 19, 60, 408), "empty underground pocket y=408 MUST be caught");
        assert!(is_buried_underground(&grid, &types, 19, 60, 480), "bottom rim y=480 MUST be caught");
        assert!(!is_buried_underground(&grid, &types, 19, 60, 360), "surface floor y=360 is safe");
        // Left portal sill at x=20 (gx=0, r14=0, r15=0x200e) stays walkable!
        assert_eq!(find_walkable_floor_y(&grid, &types, 20, 360), Some(360));
        assert!(!is_buried_underground(&grid, &types, 19, 20, 360));

        // Real SV3 Map 6 (gx=2): r14(y=336)=0x2, r15=0x0, r16..r18=0xe rock fill, r19(y=456)=0x200e
        let (w6, h6) = (10usize, 20usize);
        let mut t6 = vec![0i32; w6 * h6];
        t6[14 * w6 + 2] = T_TOP;
        t6[16 * w6 + 2] = 0xe;
        t6[17 * w6 + 2] = 0xe;
        t6[18 * w6 + 2] = 0xe;
        t6[19 * w6 + 2] = 0x200e;
        let g6 = MapGrid { tmw: w6 as u16, tmh: h6 as u16, maps: vec![0; w6 * h6] };
        assert_eq!(lowest_walkable_floor_y(&g6, &t6, 60), Some(336), "must ignore 0xe underground rock fill");
        assert!(is_buried_underground(&g6, &t6, 6, 60, 384));
        assert!(!is_buried_underground(&g6, &t6, 6, 60, 336));
    }
}
