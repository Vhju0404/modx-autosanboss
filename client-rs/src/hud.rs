//! Compact MOD X BOSS HUD overlay & visual relay coordinate sync for `nro-client.exe`.

use std::cell::RefCell;

use cs_rt::{CsArr, CsObj, CsRef, CsStr, FromCsObj};
use nro_game::gen::{mResources, Char, ChatPopup, GameCanvas, GameScr, LoginScr, Mob, MsgDlg, PKFlag, ServerListScreen};
use nro_game::platform::{mFont, mGraphics, set_eco_mode, GameConfig, GameViewport, SettingsStore};
use nro_swarm::bot::boss_catalog::is_hostile_boss_char;
use nro_swarm::relay::RelaySyncFrame;
use nro_swarm::state::SessionState;

#[derive(Default, Clone)]
pub struct HudOverlayState {
    pub show: bool,
    pub stt_tag: String,
    pub line1: String,
    pub line2: String,
    pub line3: String,
}

thread_local! {
    static HUD_OVERLAY: RefCell<HudOverlayState> = const { RefCell::new(HudOverlayState {
        show: true,
        stt_tag: String::new(),
        line1: String::new(),
        line2: String::new(),
        line3: String::new(),
    }) };
}

pub fn extract_stt_tag_from_title(title: &str) -> String {
    let digits: String = title.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() { String::new() } else { format!("#{}", digits) }
}

pub fn set_hud_window_meta(title: &str) {
    let tag = extract_stt_tag_from_title(title);
    HUD_OVERLAY.with(|h| h.borrow_mut().stt_tag = tag);
}

pub fn reset_hud_overlay() {
    HUD_OVERLAY.with(|h| {
        let mut b = h.borrow_mut();
        b.show = true;
        b.line1.clear();
        b.line2.clear();
        b.line3.clear();
    });
}

pub fn set_hud_overlay(show: bool, line1: String, line2: String, line3: String) {
    HUD_OVERLAY.with(|h| {
        let mut b = h.borrow_mut();
        b.show = show;
        if show {
            b.line1 = line1;
            b.line2 = line2;
            b.line3 = line3;
        }
    });
}

pub(crate) fn digit_bitmap(ch: char) -> Option<[u8; 7]> {
    Some(match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b10100, 0b00100, 0b00100, 0b00100, 0b11111],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        _ => return None,
    })
}

fn draw_stt_badge(g: &CsRef<mGraphics>, stt_tag: &str, lw: i32, box_x: i32, has_hud_box: bool) {
    let digits: Vec<char> = stt_tag.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return;
    }
    let cell = if !has_hud_box { if digits.len() <= 3 { 5 } else { 4 } } else if digits.len() <= 3 { 4 } else { 3 };
    let gw = 5 * cell;
    let gh = 7 * cell;
    let gap = cell;
    let pad_x = (cell * 2).max(6);
    let pad_y = cell.max(4);
    let text_w = (digits.len() as i32) * gw + ((digits.len() as i32 - 1).max(0)) * gap;
    let pill_w = text_w + pad_x * 2;
    let pill_h = gh + pad_y * 2;
    let pill_x = if has_hud_box {
        let gap_left = 152i32.min((box_x - pill_w - 4).max(4));
        let gap_w = (box_x - 4 - gap_left).max(pill_w);
        (gap_left + (gap_w - pill_w) / 2).clamp(4, (lw - pill_w - 4).max(4))
    } else {
        ((lw - pill_w) / 2).max(4)
    };
    let pill_y = if has_hud_box { 3i32 } else { 6i32 };

    mGraphics::reset(g);
    mGraphics::fillRect_color(g, pill_x, pill_y, pill_w, pill_h, 0x160B29, 245);
    mGraphics::setColor(g, 0x38BDF8);
    mGraphics::drawRect(g, pill_x, pill_y, pill_w, pill_h);
    let start_x = pill_x + pad_x;
    let start_y = pill_y + pad_y;
    for (di, &ch) in digits.iter().enumerate() {
        let Some(rows) = digit_bitmap(ch) else { continue };
        let ox = start_x + (di as i32) * (gw + gap);
        mGraphics::setColor(g, 0xFDE047);
        for (ry, &bits) in rows.iter().enumerate() {
            for cx in 0..5 {
                if (bits & (1 << (4 - cx))) != 0 {
                    mGraphics::fillRect(g, ox + cx * cell, start_y + (ry as i32) * cell, cell, cell);
                }
            }
        }
    }
}

pub fn paint_boss_hud_overlay(g: CsRef<mGraphics>) {
    HUD_OVERLAY.with(|h| {
        let b = h.borrow();
        let lw = GameViewport::get_LogicalWidth();
        let box_w = 196i32.min((lw - 118).max(120));
        let box_x = (lw - box_w - 6).max(4);
        let box_y = 4i32;
        let box_h = 38i32;
        let has_hud_box = b.show && !b.line1.is_empty();

        if !b.stt_tag.is_empty() {
            draw_stt_badge(&g, &b.stt_tag, lw, box_x, has_hud_box);
        }
        if !has_hud_box {
            mGraphics::reset(&g);
            return;
        }
        mGraphics::reset(&g);
        mGraphics::fillRect_color(&g, box_x, box_y, box_w, box_h, 0x0C1324, 230);
        mGraphics::setColor(&g, 0x38BDF8);
        mGraphics::drawRect(&g, box_x, box_y, box_w, box_h);

        mGraphics::setClip(&g, box_x + 3, box_y + 2, box_w - 6, box_h - 4);
        let f_yel = mFont::get_tahoma_7b_yellowSmall();
        let f_wht = mFont::get_tahoma_7_whiteSmall();
        let f_st = mFont::get_tahoma_7_white();
        if !f_yel.is_null() {
            mFont::drawString(&f_yel, g.clone(), CsStr::from(b.line1.as_str()), box_x + 4, box_y + 2, 0);
        }
        if !f_wht.is_null() {
            mFont::drawString(&f_wht, g.clone(), CsStr::from(b.line2.as_str()), box_x + 4, box_y + 14, 0);
        }
        if !f_st.is_null() && !b.line3.is_empty() {
            mFont::drawString(&f_st, g.clone(), CsStr::from(b.line3.as_str()), box_x + 4, box_y + 25, 0);
        }
        mGraphics::reset(&g);
    });
}

pub fn dismiss_obstructing_popups() {
    let cur = GameCanvas::get_currentScreen();
    if cur.is_null() || !GameScr::is_instance(&cur) {
        return;
    }
    let srv_pop = ChatPopup::get_serverChatPopUp();
    if !srv_pop.is_null() {
        ChatPopup::perform(&srv_pop, 1001, CsObj::Null);
    }
    let ch_pop = Char::get_chatPopup();
    if !ch_pop.is_null() {
        ChatPopup::perform(&ch_pop, 1001, CsObj::Null);
    }
    let dlg = GameCanvas::get_currentDialog();
    if !dlg.is_null() && MsgDlg::is_instance(&dlg) && !MsgDlg::f(&dlg).isWait.get() {
        GameCanvas::endDlg();
    }
}

pub fn apply_viewer_eco(blackout: bool) {
    set_eco_mode(blackout, true, true, true, true);
}

/// Pin `myCharz` visual position to the bot's authoritative `(cx, cy)` on every visible 30-FPS frame
/// while auto is driving so `nro-game`'s local gravity (`Char::update`, `statusMe=4`) never drops the
/// character through floor crusts into the underground void between relay sync ticks (ported 1-to-1 from `Auto Up Zin`).
pub fn pin_bot_visual_position(cx: i16, cy: i16, cdir: i8) {
    if cx <= 0 || cy <= 0 {
        return;
    }
    let me = Char::myCharz();
    if me.is_null() {
        return;
    }
    let mr = me.r();
    mr.cx.set(cx as i32);
    mr.cy.set(cy as i32);
    mr.cxSend.set(cx as i32);
    mr.cySend.set(cy as i32);
    mr.cvx.set(0);
    mr.cvy.set(0);
    if cdir != 0 {
        mr.cdir.set(if cdir < 0 { -1 } else { 1 });
    }
    if matches!(mr.statusMe.get(), 4 | 10) {
        mr.statusMe.set(1);
    }
}

pub fn apply_relay_sync_visual(frame: &RelaySyncFrame, prev_hits: u32) {
    let me = Char::myCharz();
    if me.is_null() {
        return;
    }
    let mr = me.r();
    let nx = frame.cx as i32;
    let ny = frame.cy as i32;
    let dx = (nx - mr.cx.get()).abs();
    let dy = (ny - mr.cy.get()).abs();
    let mut dir = if frame.cdir < 0 { -1 } else { 1 };
    mr.cx.set(nx);
    mr.cy.set(ny);
    mr.cxSend.set(nx);
    mr.cySend.set(ny);
    mr.cvx.set(0);
    mr.cvy.set(0);
    mr.statusMe.set(if dy > 6 { 3 } else if dx > 4 { 2 } else { 1 });
    if frame.target_mob_id >= 0 {
        let vm = GameScr::get_vMob();
        if !vm.is_null() {
            for i in 0..vm.r().size() {
                let m = <CsRef<Mob> as FromCsObj>::from_obj(&vm.r().element_at(i));
                if !m.is_null() && m.r().mobId.get() == (frame.target_mob_id as i32) {
                    if frame.total_hits > prev_hits {
                        dir = if m.r().x.get() >= nx { 1 } else { -1 };
                    }
                    mr.mobFocus.set(m);
                    break;
                }
            }
        }
    }
    mr.cdir.set(dir);
    if mr.cFlag.get() != frame.c_flag {
        mr.cFlag.set(frame.c_flag);
    }
    if frame.c_flag > 0 && mr.flagImage.get() <= 0 {
        let vf = GameScr::get_vFlag();
        if !vf.is_null() {
            for i in 0..vf.r().size() {
                let f = <CsRef<PKFlag> as FromCsObj>::from_obj(&vf.r().element_at(i));
                if !f.is_null() && f.r().cflag.get() == frame.c_flag {
                    mr.flagImage.set(f.r().IDimageFlag.get());
                    break;
                }
            }
        }
    }
}

pub fn render_boss_hud_snapshot(
    show_hud: bool,
    mask_credentials: bool,
    measured_fps: u32,
    paused: bool,
    status_text: &str,
    st: &SessionState,
) {
    if !show_hud || !st.in_world() {
        set_hud_overlay(false, String::new(), String::new(), String::new());
        return;
    }
    let name = if mask_credentials { "***".to_string() } else { st.char_name.clone() };
    let mode_tag = if paused { " [F3 TAY]" } else { " [0ms]" };
    let l1 = format!("{} - M{} K{} - {}FPS{}", name, st.map_id, st.zone_id, measured_fps, mode_tag);
    let boss_opt = st.others.iter().find(|c| is_hostile_boss_char(c, st.char_id));
    let l2 = if let Some(b) = boss_opt {
        format!("BOSS: {} ({}/{})", b.name, fmt_num(b.hp), fmt_num(b.max_hp))
    } else {
        let z_p = st.zones.iter().find(|z| z.zone_id == st.zone_id).map(|z| (z.num_players, z.max_players)).unwrap_or(((st.count_other_players() + 1) as i8, 15));
        format!("Khu: {}/{} | HP {} | NV#{}", z_p.0, z_p.1, fmt_num(st.hp), st.task.task_id)
    };
    let l3 = status_text.replace('—', "-");
    set_hud_overlay(true, l1, l2, l3);
}

fn fmt_num(p: i64) -> String {
    if p >= 1_000_000_000 { format!("{:.2}B", p as f64 / 1e9) }
    else if p >= 1_000_000 { format!("{:.1}M", p as f64 / 1e6) }
    else if p >= 1_000 { format!("{}K", p / 1_000) }
    else { p.to_string() }
}

pub fn sync_server_list_selection(target_name: &str, target_host: &str, target_port: u16) {
    let host = target_host.trim();
    if host.is_empty() || target_port == 0 {
        return;
    }
    GameConfig::set_ServerIp(CsStr::from(host));
    GameConfig::set_ServerPort(target_port as i32);
    let label = if target_name.trim().is_empty() { host } else { target_name.trim() };
    ServerListScreen::set_nameServer(CsArr::from_vec(vec![CsStr::from(label)]));
    ServerListScreen::set_address(CsArr::from_vec(vec![CsStr::from(host)]));
    ServerListScreen::set_port(CsArr::from_vec(vec![target_port as i16]));
    ServerListScreen::set_language(CsArr::from_vec(vec![0i8]));
    ServerListScreen::set_typeSv(CsArr::from_vec(vec![0i8]));
    ServerListScreen::set_isNew(CsArr::from_vec(vec![0i8]));
    ServerListScreen::set_hasConnected(CsArr::from_vec(vec![false, false]));
    ServerListScreen::set_ipSelect(0);
    SettingsStore::SaveServerIndex(0);
    LoginScr::set_serverName(CsStr::from(label));
    let ss = GameCanvas::get_serverScreen();
    if !ss.is_null() {
        let cmds = ServerListScreen::f(&ss).cmd.get();
        let btn_idx = 2 + ServerListScreen::f(&ss).nCmdPlay.get();
        if !cmds.is_null() && btn_idx >= 0 && btn_idx < cmds.len() {
            let cmd = cmds.get(btn_idx);
            if !cmd.is_null() {
                let prefix = mResources::get_server();
                let prefix_str = if prefix.is_null() || prefix.as_str().is_empty() { "Máy chủ" } else { prefix.as_str() };
                cmd.r().caption.set(CsStr::from(format!("{}: {}", prefix_str, label).as_str()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{digit_bitmap, extract_stt_tag_from_title};

    #[test]
    fn stt_badge_parses_boss_window_titles() {
        assert_eq!(extract_stt_tag_from_title("1 | MODX BOSS | acc1 [SV7]"), "#1");
        assert_eq!(extract_stt_tag_from_title("24 | MODX BOSS | Acc#24 [SUPER1]"), "#24");
        assert_eq!(extract_stt_tag_from_title("MODX BOSS"), "");
        for d in '0'..='9' {
            assert!(digit_bitmap(d).is_some());
        }
    }
}
