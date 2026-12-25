//! Boss combat, survival buffs, safe anti-agro cornering, Last-Hit yield guard, and boss-drop auto-loot.

use std::sync::Arc;

use crate::bot::boss_catalog::{boss_name_matches_any, is_hostile_boss_char};
use crate::bot::profile::{BossBotProfile, BossSighting};
use crate::proto::codec::Packet;
use crate::proto::tx;
use crate::state::{OtherCharState, SessionState};
use crate::world::nav_move::{fast_nav_move_to, teleport_to};
use crate::world::shared::{SharedWorld, SkillMeta};

/// Non-attack support / buff skill template IDs (ground truth matching `auto-up-sm-pro`).
pub const SUPPORT_SKILL_IDS: &[i8] = &[6, 7, 8, 12, 13, 14, 19, 21];
/// Slow cast / utility target skills skipped in Auto mode unless explicitly ticked in 3-planet combo.
const AUTO_SKIP_ATTACK_IDS: &[i8] = &[10, 11, 18, 20, 22, 23];

const TDHS_TPL: i8 = 6;
const HEAL_TPL: i8 = 7;
const REGEN_TPL: i8 = 8;
const EGG_TPL: i8 = 12;
const MONKEY_TPL: i8 = 13;
const EXPLODE_TPL: i8 = 14;
const SHIELD_TPL: i8 = 19;
const WHISTLE_TPL: i8 = 21;

/// Collect all living hostile bosses in `st.others` matching `target_names` (empty = any real boss).
pub fn collect_matching_bosses(st: &SessionState, target_names: &[String]) -> Vec<BossSighting> {
    st.others
        .iter()
        .filter(|c| is_hostile_boss_char(c, st.char_id) && boss_name_matches_any(&c.name, target_names))
        .map(|c| BossSighting {
            char_id: c.char_id,
            name: c.name.clone(),
            hp: c.hp,
            max_hp: c.max_hp,
            x: c.x,
            y: c.y,
        })
        .collect()
}

/// Pick lowest-HP living matching boss (breaks ties by closest distance).
pub fn find_best_boss<'a>(st: &'a SessionState, target_names: &[String]) -> Option<&'a OtherCharState> {
    st.others
        .iter()
        .filter(|c| is_hostile_boss_char(c, st.char_id) && boss_name_matches_any(&c.name, target_names))
        .min_by_key(|c| {
            let dist = (st.cx - c.x).abs() as i64 + (st.cy - c.y).abs() as i64;
            (c.hp, dist)
        })
}

/// True when a non-VIP fighter must hold fire so VIP Acc Chính can land the Last-Hit.
pub fn should_hold_fire_for_lasthit(boss_hp: i64, boss_max_hp: i64, stop_hp_pct: i32, role: &str) -> bool {
    if stop_hp_pct <= 0 || role.eq_ignore_ascii_case("vip") || boss_max_hp <= 0 || boss_hp <= 0 {
        return false;
    }
    let pct = (boss_hp.saturating_mul(100)) / boss_max_hp;
    pct <= stop_hp_pct as i64
}

/// Compute an anti-agro safe corner far from all living bosses in the zone (`>= 220px` away when map allows).
pub fn compute_safe_corner(st: &SessionState, target_names: &[String]) -> (i16, i16) {
    let max_w = st.map_grid.as_ref().map(|g| (g.pxw() - 48).max(96)).unwrap_or(1200);
    let left_x: i16 = 60;
    let right_x: i16 = (max_w - 60).max(120);
    let mid_x = (left_x + right_x) / 2;

    let boss_x = find_best_boss(st, target_names)
        .or_else(|| {
            st.others
                .iter()
                .find(|c| is_hostile_boss_char(c, st.char_id))
        })
        .map(|b| b.x);

    let safe_x = match boss_x {
        Some(bx) if bx >= mid_x => left_x,
        Some(_) => right_x,
        None => {
            if (st.cx - left_x).abs() <= (st.cx - right_x).abs() {
                left_x
            } else {
                right_x
            }
        }
    };
    let floor_y = st
        .map_grid
        .as_ref()
        .map(|g| g.find_floor_y(&st.tile_types, safe_x, st.cy.max(120)))
        .unwrap_or(st.cy.max(120));
    // Hover 72px above ground so ground-hugging bosses don't touch easily, clamped safely inside map.
    let safe_y = (floor_y - 72).max(72);
    (safe_x, safe_y)
}

/// Find skill by template ID if learned, off cooldown, and enough MP.
fn find_ready_skill(
    st: &SessionState,
    world: &Arc<SharedWorld>,
    tpl_id: i8,
    now_ms: i64,
) -> Option<SkillMeta> {
    let meta = world.meta.read().ok()?;
    for sid in &st.skill_ids {
        let Some(sk) = meta.skills.get(sid) else { continue };
        if sk.template_id != tpl_id {
            continue;
        }
        if !is_skill_ready(st, sk, now_ms) {
            return None;
        }
        return Some(sk.clone());
    }
    None
}

pub fn is_skill_ready(st: &SessionState, sk: &SkillMeta, now_ms: i64) -> bool {
    let last = st.skill_last_use_ms.get(&sk.skill_id).copied().unwrap_or(0);
    let cd = (sk.cooldown_ms as i64).max(320);
    if last > 0 && now_ms - last < cd {
        return false;
    }
    let need_mp = if sk.mana_use_type == 1 {
        (st.mp_max * sk.mana_use as i64) / 100
    } else {
        sk.mana_use as i64
    };
    st.mp >= need_mp
}

/// Try eating a Magic Bean (type 6 SSOT) when HP/MP dips below thresholds.
pub fn try_eat_bean(
    st: &mut SessionState,
    world: &Arc<SharedWorld>,
    hp_pct_thr: i32,
    mp_pct_thr: i32,
    last_bean_ms: &mut i64,
    now_ms: i64,
    out: &mut Vec<Packet>,
) -> bool {
    if st.is_die || (*last_bean_ms > 0 && now_ms - *last_bean_ms < 2_500) {
        return false;
    }
    if st.hp_percent() > hp_pct_thr && st.mp_percent() > mp_pct_thr {
        return false;
    }
    let Some(tpl_id) = st.find_bean_template_id(world) else {
        return false;
    };
    *last_bean_ms = now_ms;
    out.push(tx::use_item(0, 1, -1, tpl_id));
    true
}

/// Try activating Shield `#19` (LockZone / FightBoss) or combat buffs (`#13`, `#21`, `#12`, `#7`, `#8`, `#6`, `#14`)
/// using exact TeaMobi v250 `skill_not_focus` status codes.
pub fn try_survival_buffs(
    st: &mut SessionState,
    world: &Arc<SharedWorld>,
    shield_only: bool,
    combo_ids: &[i8],
    last_buff_ms: &mut i64,
    now_ms: i64,
    out: &mut Vec<Packet>,
) -> Option<&'static str> {
    if st.is_die || (*last_buff_ms > 0 && now_ms - *last_buff_ms < 850) {
        return None;
    }
    let use_combo = !combo_ids.is_empty();
    let allow = |tpl: i8| !use_combo || combo_ids.contains(&tpl);

    // 1. Khiên năng lượng (#19 -> status 9)
    if shield_only || allow(SHIELD_TPL) {
        if let Some(sk) = find_ready_skill(st, world, SHIELD_TPL, now_ms) {
            if st.selected_skill_tpl != SHIELD_TPL as i16 {
                st.selected_skill_tpl = SHIELD_TPL as i16;
                out.push(tx::select_skill(SHIELD_TPL as i16));
            }
            out.push(tx::skill_not_focus(9));
            st.skill_last_use_ms.insert(sk.skill_id, now_ms);
            *last_buff_ms = now_ms;
            return Some("Khiên năng lượng");
        }
    }
    if shield_only {
        return None;
    }
    // 2. Trị thương (#7) / Tái tạo năng lượng (#8 -> status 1) when HP or MP < 55%
    if st.hp_percent() < 55 || st.mp_percent() < 55 {
        if allow(HEAL_TPL) {
            if let Some(sk) = find_ready_skill(st, world, HEAL_TPL, now_ms) {
                if st.selected_skill_tpl != HEAL_TPL as i16 {
                    st.selected_skill_tpl = HEAL_TPL as i16;
                    out.push(tx::select_skill(HEAL_TPL as i16));
                }
                out.push(tx::self_heal_char(st.char_id));
                st.skill_last_use_ms.insert(sk.skill_id, now_ms);
                *last_buff_ms = now_ms;
                return Some("Trị thương");
            }
        }
        if !st.is_charge && allow(REGEN_TPL) {
            if let Some(sk) = find_ready_skill(st, world, REGEN_TPL, now_ms) {
                if st.selected_skill_tpl != REGEN_TPL as i16 {
                    st.selected_skill_tpl = REGEN_TPL as i16;
                    out.push(tx::select_skill(REGEN_TPL as i16));
                }
                out.push(tx::skill_not_focus(1));
                st.is_charge = true;
                st.skill_last_use_ms.insert(sk.skill_id, now_ms);
                *last_buff_ms = now_ms;
                return Some("Tái tạo");
            }
        }
    }
    // 3. Biến khỉ (#13 -> 6) / Huýt sáo (#21 -> 10) / Đẻ trứng (#12 -> 8)
    for (tpl, status, label) in [
        (MONKEY_TPL, 6i8, "Biến khỉ"),
        (WHISTLE_TPL, 10i8, "Huýt sáo"),
        (EGG_TPL, 8i8, "Đẻ trứng"),
    ] {
        if !allow(tpl) {
            continue;
        }
        if let Some(sk) = find_ready_skill(st, world, tpl, now_ms) {
            if st.selected_skill_tpl != tpl as i16 {
                st.selected_skill_tpl = tpl as i16;
                out.push(tx::select_skill(tpl as i16));
            }
            out.push(tx::skill_not_focus(status));
            st.skill_last_use_ms.insert(sk.skill_id, now_ms);
            *last_buff_ms = now_ms;
            return Some(label);
        }
    }
    // 4. Explicit-only support skills in 3-planet combo: TDHS (#6 -> 0), Tự Phát Nổ (#14 -> 7)
    if use_combo {
        for (tpl, status, label) in [(TDHS_TPL, 0i8, "Thái Dương Hạ San"), (EXPLODE_TPL, 7i8, "Tự Phát Nổ")] {
            if !combo_ids.contains(&tpl) {
                continue;
            }
            if let Some(sk) = find_ready_skill(st, world, tpl, now_ms) {
                if st.selected_skill_tpl != tpl as i16 {
                    st.selected_skill_tpl = tpl as i16;
                    out.push(tx::select_skill(tpl as i16));
                }
                out.push(tx::skill_not_focus(status));
                st.skill_last_use_ms.insert(sk.skill_id, now_ms);
                *last_buff_ms = now_ms;
                return Some(label);
            }
        }
    }
    None
}

/// Pick best attack skill (respecting user-selected 3-planet `profile.attack_skill_ids` if non-empty).
pub fn pick_boss_attack_skill(
    st: &SessionState,
    profile: &BossBotProfile,
    world: &Arc<SharedWorld>,
    now_ms: i64,
) -> Option<SkillMeta> {
    let meta = world.meta.read().ok()?;
    let mut best: Option<(i32, SkillMeta)> = None;
    let use_filter = !profile.attack_skill_ids.is_empty();
    let has_attack_in_filter = use_filter
        && profile
            .attack_skill_ids
            .iter()
            .any(|id| !SUPPORT_SKILL_IDS.contains(id));

    for sid in &st.skill_ids {
        let Some(sk) = meta.skills.get(sid) else { continue };
        let tid = sk.template_id;
        if SUPPORT_SKILL_IDS.contains(&tid) {
            continue;
        }
        if has_attack_in_filter {
            if !profile.attack_skill_ids.contains(&tid) {
                continue;
            }
            if sk.skill_type != 1 && sk.skill_type != 3 && sk.skill_type != 4 {
                continue;
            }
        } else {
            if AUTO_SKIP_ATTACK_IDS.contains(&tid) {
                continue;
            }
            if sk.skill_type != 1 && sk.skill_type != 4 {
                continue;
            }
        }
        if !is_skill_ready(st, sk, now_ms) {
            continue;
        }
        let score = if sk.skill_type == 4 { 260 } else { 140 }
            + (sk.damage as i32 / 10)
            - sk.cooldown_ms / 60;
        if best.as_ref().map(|(bs, _)| score > *bs).unwrap_or(true) {
            best = Some((score, sk.clone()));
        }
    }
    if best.is_some() {
        return best.map(|(_, s)| s);
    }
    // Fallback if selected skills are all on cooldown -> basic fast attack skill
    if has_attack_in_filter {
        for sid in &st.skill_ids {
            let Some(sk) = meta.skills.get(sid) else { continue };
            if !SUPPORT_SKILL_IDS.contains(&sk.template_id)
                && !AUTO_SKIP_ATTACK_IDS.contains(&sk.template_id)
                && (sk.skill_type == 1 || sk.skill_type == 4)
                && is_skill_ready(st, sk, now_ms)
            {
                return Some(sk.clone());
            }
        }
    }
    None
}

pub fn effective_skill_range(sk: &SkillMeta) -> (i16, i16) {
    let rx = sk.dx.clamp(40, 220);
    let ry = sk.dy.clamp(40, 180);
    (rx, ry)
}

/// Move one bounded step toward `(tx_pos, ty_pos)` respecting TĐLT fast-blink when available.
pub fn step_move_to(
    st: &mut SessionState,
    last_move_ms: &mut i64,
    tx_pos: i16,
    ty_pos: i16,
    snap_floor: bool,
    now_ms: i64,
    out: &mut Vec<Packet>,
) -> bool {
    if (st.cx - tx_pos).abs() <= 24 && (st.cy - ty_pos).abs() <= 24 {
        return true;
    }
    if *last_move_ms > 0 && now_ms - *last_move_ms < 220 {
        return false;
    }
    *last_move_ms = now_ms;
    fast_nav_move_to(st, tx_pos, ty_pos, snap_floor, 96, now_ms, out)
}

/// Pick closest lootable ground item (belongs to self or public `player_id <= 0`), moving and picking in separate ticks.
pub fn try_loot_boss_drops(
    st: &mut SessionState,
    last_move_ms: &mut i64,
    last_pick_ms: &mut i64,
    now_ms: i64,
    out: &mut Vec<Packet>,
) -> Option<String> {
    let target = st
        .items
        .iter()
        .filter(|it| it.player_id <= 0 || it.player_id == st.char_id)
        .min_by_key(|it| (st.cx - it.x).abs() as i32 + (st.cy - it.y).abs() as i32)
        .cloned()?;

    let dx = (st.cx - target.x).abs();
    let dy = (st.cy - target.y).abs();
    if dx > 36 || dy > 48 {
        if *last_move_ms == 0 || now_ms - *last_move_ms >= 220 {
            *last_move_ms = now_ms;
            teleport_to(st, target.x, target.y, false, out);
        }
        return Some(format!("Nhặt đồ Boss #{}", target.template_id));
    }
    if *last_pick_ms == 0 || now_ms - *last_pick_ms >= 350 {
        *last_pick_ms = now_ms;
        st.pick_tx = st.pick_tx.saturating_add(1);
        out.push(tx::pick_item(target.item_map_id));
    }
    Some(format!("Đang nhặt đồ #{}", target.template_id))
}
