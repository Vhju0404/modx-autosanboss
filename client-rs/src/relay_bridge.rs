//! Lightweight relay bridge connecting `nro_game::GameApp` (30 FPS Win32 viewer)
//! to `nro-swarm.exe` loopback relay (`127.0.0.1:<relay_port>`) with 0ms disconnect.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cs_rt::current_time_millis;
use nro_game::gen::{
    mResources, mScreen, Char, Controller, GameCanvas, LoginScr, ServerListScreen, Service,
    SplashScr,
};
use nro_game::platform::{
    send_raw_packet, set_disconnect_tap, set_hud_painter, set_mask_credentials, set_packet_tap,
    set_service_tx_filter, set_suppress_zone_panel, GameConfig, ModConfig, ModHost, Session_ME,
    Session_ME2,
};
use nro_swarm::proto::codec::Packet;
use nro_swarm::proto::{rx, tx};
use nro_swarm::state::{ScreenPhase, SessionState};
use nro_swarm::world::shared::SharedWorld;

use crate::hud::{
    apply_relay_sync_visual, dismiss_obstructing_popups, paint_boss_hud_overlay,
    pin_bot_visual_position, render_boss_hud_snapshot, reset_hud_overlay,
    sync_server_list_selection,
};

thread_local! {
    static RX_TAP_QUEUE: RefCell<VecDeque<(bool, i8, Vec<u8>)>> = const { RefCell::new(VecDeque::new()) };
    static DISCONNECT_TAP_QUEUE: RefCell<VecDeque<bool>> = const { RefCell::new(VecDeque::new()) };
    static BOT_DRIVING_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

const MAX_TAP_QUEUE: usize = 2048;

pub struct RelayBridge {
    pub world: Arc<SharedWorld>,
    pub st: SessionState,
    pub relay_port: u16,
    pub server_label: String,
    pub show_hud: bool,
    pub paused: bool,
    pub mask_credentials: bool,
    pub black_screen: bool,
    pub measured_fps: u32,
    pub status_text: String,
    pub quit_requested: bool,
    connect_io: bool,
    started_at: Instant,
    ever_connected: bool,
    login_sent: bool,
    handshake_ready_at: Option<Instant>,
    last_connect_attempt: Option<Instant>,
    last_relay_hits: u32,
}

impl RelayBridge {
    pub fn new(
        world: Arc<SharedWorld>,
        relay_port: u16,
        server_label: String,
        privacy: bool,
        connect_io: bool,
    ) -> Self {
        RX_TAP_QUEUE.with(|q| q.borrow_mut().clear());
        DISCONNECT_TAP_QUEUE.with(|q| q.borrow_mut().clear());
        reset_hud_overlay();

        set_packet_tap(Some(Box::new(|is_main, cmd, data| {
            RX_TAP_QUEUE.with(|q| {
                let mut dq = q.borrow_mut();
                if dq.len() >= MAX_TAP_QUEUE {
                    dq.pop_front();
                }
                dq.push_back((is_main, cmd, data.to_vec()));
            });
        })));

        set_disconnect_tap(Some(Box::new(|is_main| {
            DISCONNECT_TAP_QUEUE.with(|q| {
                let mut dq = q.borrow_mut();
                if dq.len() >= 32 {
                    dq.pop_front();
                }
                dq.push_back(is_main);
            });
        })));

        set_hud_painter(Some(Box::new(paint_boss_hud_overlay)));
        set_suppress_zone_panel(true);
        set_service_tx_filter(Some(Box::new(|cmd| {
            if cmd == 126 {
                return false;
            }
            if cmd == -7 && BOT_DRIVING_ACTIVE.with(|c| c.get()) {
                return false;
            }
            true
        })));
        set_mask_credentials(privacy);

        Self {
            world,
            st: SessionState::default(),
            relay_port,
            server_label,
            show_hud: true,
            paused: false,
            mask_credentials: privacy,
            black_screen: false,
            measured_fps: 30,
            status_text: "Đang gắn Relay 0ms...".into(),
            quit_requested: false,
            connect_io,
            started_at: Instant::now(),
            ever_connected: false,
            login_sent: false,
            handshake_ready_at: None,
            last_connect_attempt: None,
            last_relay_hits: 0,
        }
    }

    pub fn send_relay_pause_toggle(&self) {
        if self.relay_port > 0 {
            send_raw_packet(
                true,
                nro_swarm::relay::RELAY_SYNC_CMD,
                vec![if self.paused { 1 } else { 0 }],
            );
        }
    }

    pub fn tick(&mut self, connected: bool) -> (bool, bool) {
        set_suppress_zone_panel(!self.paused);
        BOT_DRIVING_ACTIVE.with(|c| c.set(self.st.in_world() && !self.paused));
        let now_ms = self.started_at.elapsed().as_millis() as i64;
        if connected {
            self.ever_connected = true;
        }

        let mut drained = 0usize;
        while drained < 256 {
            let Some((_is_main, cmd, data)) = RX_TAP_QUEUE.with(|q| q.borrow_mut().pop_front()) else {
                break;
            };
            drained += 1;
            if cmd == nro_swarm::relay::RELAY_SYNC_CMD {
                if let Some(frame) = nro_swarm::relay::decode_relay_sync_frame(&data) {
                    self.st.cx = frame.cx;
                    self.st.cy = frame.cy;
                    self.st.cdir = frame.cdir;
                    self.st.c_flag = frame.c_flag;
                    self.paused = frame.paused;
                    if !frame.status.is_empty() {
                        self.status_text = frame.status.clone();
                    }
                    if self.mask_credentials != frame.privacy {
                        self.mask_credentials = frame.privacy;
                        set_mask_credentials(frame.privacy);
                    }
                    let prev = self.last_relay_hits;
                    self.last_relay_hits = frame.total_hits;
                    if !frame.paused {
                        apply_relay_sync_visual(&frame, prev);
                    }
                }
                continue;
            }
            let pkt = Packet { cmd, data };
            let _ = rx::handle_packet(&pkt, &mut self.st, &self.world, now_ms);
        }

        let mut main_disc = false;
        while let Some(is_main) = DISCONNECT_TAP_QUEUE.with(|q| q.borrow_mut().pop_front()) {
            if is_main {
                main_disc = true;
                if self.ever_connected || self.started_at.elapsed() >= Duration::from_secs(6) {
                    self.quit_requested = true;
                }
                self.st = SessionState::default();
                self.login_sent = false;
                self.handshake_ready_at = None;
            }
        }

        // Drive pre-world instant relay attach (`GameCanvas::connect()` -> `cmd=0 __RELAY__` -> `finishUpdate`)
        if self.st.phase != ScreenPhase::InWorld && self.connect_io && self.relay_port > 0 {
            if !connected && self.started_at.elapsed() >= Duration::from_secs(8) {
                self.quit_requested = true;
            } else {
                if connected
                    && LoginScr::get_isUpdateAll()
                    && !LoginScr::get_isUpdateData()
                    && !LoginScr::get_isUpdateItem()
                    && !LoginScr::get_isUpdateMap()
                    && !LoginScr::get_isUpdateSkill()
                {
                    LoginScr::set_isUpdateAll(false);
                    Service::finishUpdate_a0(&Service::gI());
                }
                ModConfig::set_OverrideLoginTimer(true);
                ServerListScreen::set_isAutoConect(false);
                ServerListScreen::set_isAutoLogin(false);
                GameCanvas::set_lastTimePress(current_time_millis());
                let cur = GameCanvas::get_currentScreen();
                if !cur.is_null() && SplashScr::is_instance(&cur) && SplashScr::get_splashScrStat() >= 1 {
                    SplashScr::set_splashScrStat(150);
                }
                if !cur.is_null() && !SplashScr::is_instance(&cur) {
                    if !connected && !Session_ME::get_connecting() {
                        let ready = self
                            .last_connect_attempt
                            .map(|t| t.elapsed() >= Duration::from_secs(3))
                            .unwrap_or(true);
                        if ready {
                            self.last_connect_attempt = Some(Instant::now());
                            GameCanvas::endDlg();
                            ModHost::ApplyTargetServer();
                            sync_server_list_selection(&self.server_label, "127.0.0.1", self.relay_port);
                            Controller::set_isConnectOK(false);
                            ServerListScreen::set_loadScreen(true);
                            if GameConfig::get_Language() != (mResources::get_language() as i32) {
                                mResources::loadLanguague_a1(GameConfig::get_Language() as i8);
                            }
                            GameCanvas::connect();
                            self.status_text = "Đang nối Relay 0ms...".into();
                        }
                    } else if connected
                        && !self.login_sent
                        && Session_ME::get_HandshakeComplete()
                        && !Controller::get_isConnectOK()
                    {
                        let hs_at = *self.handshake_ready_at.get_or_insert_with(Instant::now);
                        let info_ready = Controller::get_isGet_CLIENT_INFO() && self.st.client_info_ok;
                        if info_ready || hs_at.elapsed() >= Duration::from_millis(120) {
                            if GameCanvas::get_loginScr().is_null() {
                                GameCanvas::set_loginScr(LoginScr::new_0());
                            }
                            let ls = GameCanvas::get_loginScr();
                            if !ls.is_null() && ServerListScreen::is_instance(&cur) {
                                mScreen::switchToMe(&ls);
                            }
                            self.login_sent = true;
                            let pkt = tx::login("__RELAY__", "");
                            send_raw_packet(true, pkt.cmd, pkt.data);
                            self.status_text = "Đang đồng bộ ảnh map 0ms...".into();
                        }
                    }
                }
            }
        }

        if self.st.in_world() && !self.paused {
            dismiss_obstructing_popups();
            if !self.st.is_loading_map && !Char::get_isLoadingMap() {
                pin_bot_visual_position(self.st.cx, self.st.cy, self.st.cdir);
            }
        }
        render_boss_hud_snapshot(
            self.show_hud,
            self.mask_credentials,
            self.measured_fps,
            self.paused,
            &self.status_text,
            &self.st,
        );
        (self.quit_requested, main_disc)
    }

    pub fn shutdown(&mut self) {
        BOT_DRIVING_ACTIVE.with(|c| c.set(false));
        Session_ME::close(&Session_ME::gI());
        Session_ME2::close(&Session_ME2::gI());
        set_packet_tap(None);
        set_disconnect_tap(None);
        set_service_tx_filter(None);
        set_hud_painter(None);
    }
}
