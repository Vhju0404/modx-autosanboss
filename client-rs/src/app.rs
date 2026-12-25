//! `ClientApp`: Hosts `nro_game::GameApp` + `RelayBridge` + `Win32DibPresenter`.

use std::cell::RefCell;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use nro_engine::RmsStore;
use nro_game::{GameApp, LaunchOptions};
use nro_modkit::EcoMode;
use nro_render::Win32DibPresenter;
use nro_swarm::world::shared::SharedWorld;
use serde::Deserialize;

use crate::hud::{apply_viewer_eco, sync_server_list_selection};
use crate::relay_bridge::RelayBridge;
use crate::rms_cache::{persist_public_visual_cache, seed_public_visual_cache};

pub const DEFAULT_WIDTH: i32 = 540;
pub const DEFAULT_HEIGHT: i32 = 360;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StdinLaunchPayload {
    #[serde(default)]
    pub account_id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub server_id: String,
    #[serde(default)]
    pub relay_port: u16,
    #[serde(default)]
    pub window_title: String,
    #[serde(default)]
    pub privacy_mode: bool,
    #[serde(default)]
    pub eco_mode: String,
    #[serde(default)]
    pub assets_dir: String,
}

#[derive(Debug, Clone)]
pub struct ClientCliOptions {
    pub launch: StdinLaunchPayload,
    pub assets_dir: Option<PathBuf>,
    pub width: i32,
    pub height: i32,
    pub zoom: i32,
    pub eco_mode: EcoMode,
    pub start_hidden: bool,
    pub selftest: bool,
    pub smoke_window_ms: Option<u64>,
}

impl ClientCliOptions {
    pub fn parse(args: &[String]) -> Self {
        let mut use_stdin = false;
        let mut assets_dir: Option<PathBuf> = None;
        let mut width = DEFAULT_WIDTH;
        let mut height = DEFAULT_HEIGHT;
        let mut zoom_override: Option<i32> = None;
        let mut eco_str = String::from("grid");
        let mut start_hidden = false;
        let mut selftest = false;
        let mut smoke_window_ms: Option<u64> = None;

        let mut i = 1usize;
        while i < args.len() {
            let a = args[i].as_str();
            let next = |idx: &mut usize| -> Option<&str> {
                if *idx + 1 < args.len() {
                    *idx += 1;
                    Some(args[*idx].as_str())
                } else {
                    None
                }
            };
            match a {
                "--stdin-launch" => use_stdin = true,
                "--assets" => {
                    if let Some(v) = next(&mut i) {
                        if !v.trim().is_empty() {
                            assets_dir = Some(PathBuf::from(v.trim()));
                        }
                    }
                }
                "--width" => {
                    if let Some(v) = next(&mut i) {
                        width = v.trim().parse::<i32>().unwrap_or(DEFAULT_WIDTH).clamp(160, 2560);
                    }
                }
                "--height" => {
                    if let Some(v) = next(&mut i) {
                        height = v.trim().parse::<i32>().unwrap_or(DEFAULT_HEIGHT).clamp(120, 1440);
                    }
                }
                "--zoom" => {
                    if let Some(v) = next(&mut i) {
                        zoom_override = v.trim().parse::<i32>().ok().map(|z| z.clamp(1, 4));
                    }
                }
                "--eco" | "--eco-mode" => {
                    if let Some(v) = next(&mut i) {
                        eco_str = v.trim().to_string();
                    }
                }
                "--hidden" => start_hidden = true,
                "--selftest" => selftest = true,
                "--smoke-window-ms" => {
                    if let Some(v) = next(&mut i) {
                        smoke_window_ms = Some(v.trim().parse::<u64>().unwrap_or(300).clamp(50, 10_000));
                    }
                }
                _ => {}
            }
            i += 1;
        }

        let launch = if use_stdin {
            let mut raw = String::new();
            let _ = std::io::stdin().read_to_string(&mut raw);
            let clean = raw.trim().trim_start_matches('\u{feff}');
            serde_json::from_str::<StdinLaunchPayload>(clean).unwrap_or_default()
        } else {
            StdinLaunchPayload::default()
        };

        if assets_dir.is_none() && !launch.assets_dir.trim().is_empty() {
            assets_dir = Some(PathBuf::from(launch.assets_dir.trim()));
        }
        if !launch.eco_mode.is_empty() {
            eco_str = launch.eco_mode.clone();
        }
        let eco_mode = nro_modkit::EcoRender::parse(&eco_str, EcoMode::Grid);
        let zoom = zoom_override.unwrap_or_else(|| if width < 720 || height < 480 { 1 } else { 2 });

        Self {
            launch,
            assets_dir,
            width,
            height,
            zoom,
            eco_mode,
            start_hidden,
            selftest,
            smoke_window_ms,
        }
    }
}

pub fn resolve_assets_dir(explicit: Option<&PathBuf>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        if p.join("files").is_dir() {
            return Some(p.clone());
        }
    }
    let mut candidates = vec![
        PathBuf::from("assets"),
        PathBuf::from("game/assets"),
        PathBuf::from("../assets"),
        PathBuf::from("../game/assets"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..4 {
            if let Some(dir) = cur {
                candidates.push(dir.join("assets"));
                candidates.push(dir.join("game").join("assets"));
                cur = dir.parent();
            } else {
                break;
            }
        }
    }
    candidates.into_iter().find(|c| c.join("files").is_dir())
}

pub fn compute_logical_frame_size(win_w: i32, win_h: i32, zoom: i32) -> (i32, i32) {
    let w = win_w.clamp(160, 2560);
    let h = win_h.clamp(120, 1440);
    if zoom >= 2 {
        let mut fw = w.clamp(720, 1024);
        let mut fh = h.clamp(480, 640);
        fw = (fw / zoom) * zoom;
        fh = (fh / zoom) * zoom;
        return (fw.max(640), fh.max(400));
    }
    let scale = (480.0 / (w as f64)).max(300.0 / (h as f64)).max(1.0);
    let fw = (((w as f64) * scale).round() as i32).clamp(480, 640);
    let fh = (((h as f64) * scale).round() as i32).clamp(300, 420);
    ((fw / 2) * 2, (fh / 2) * 2)
}

#[allow(dead_code)]
pub enum WindowCommand {
    Show,
    Hide,
    Resize(i32, i32),
    Quit,
}

pub struct ClientApp {
    pub game: GameApp,
    pub bridge: RelayBridge,
    pub presenter: Win32DibPresenter,
    pub window_title: String,
    pub start_hidden: bool,
    pub visible: bool,
    pub eco_mode: EcoMode,
    pub client_w: i32,
    pub client_h: i32,
    pub started_at: Instant,
    game_zoom: i32,
    last_rms_sync_ms: i64,
    temp_rms_dir: PathBuf,
    shared_rms_dir: Option<PathBuf>,
}

impl ClientApp {
    pub fn new(opts: &ClientCliOptions, connect_io: bool) -> Result<Self, String> {
        let assets_dir = resolve_assets_dir(opts.assets_dir.as_ref())
            .ok_or_else(|| "Không tìm thấy thư mục game\\assets\\files".to_string())?;
        let res_dir = assets_dir.join("files").join("res");

        let temp_rms_dir = std::env::temp_dir().join(format!("modx_boss_rms_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_rms_dir);
        let _ = fs::create_dir_all(&temp_rms_dir);
        let shared_rms_dir = assets_dir.parent().map(|p| p.join("rms_cache"));
        if connect_io {
            seed_public_visual_cache(&temp_rms_dir, shared_rms_dir.as_deref(), opts.zoom);
        }

        let world = SharedWorld::load(&res_dir);
        let bridge = RelayBridge::new(
            world,
            opts.launch.relay_port,
            opts.launch.server_id.clone(),
            opts.launch.privacy_mode,
            connect_io,
        );

        let (frame_w, frame_h) = compute_logical_frame_size(opts.width, opts.height, opts.zoom);
        let launch_opts = LaunchOptions {
            assets_dir: assets_dir.clone(),
            rms_dir: Some(temp_rms_dir.clone()),
            width: frame_w,
            height: frame_h,
            zoom: opts.zoom,
            server_index: None,
            host_override: if opts.launch.relay_port > 0 { Some("127.0.0.1".into()) } else { None },
            port_override: if opts.launch.relay_port > 0 { Some(opts.launch.relay_port as i32) } else { None },
            proxy: None,
            username: None,
            password: None,
            is_guest: false,
            managed_mode: true,
            eco_mode: matches!(opts.eco_mode, EcoMode::Lite | EcoMode::Grid),
            blackout: opts.eco_mode == EcoMode::Blackout,
            mask_credentials: opts.launch.privacy_mode,
        };

        let game = GameApp::boot(launch_opts)?;
        cs_rt::io::set_data_asset_loader(|path| {
            cs_rt::gfx::get_asset_catalog().and_then(|cat| cat.load_data_bytes(path))
        });

        let mut rms_store = RmsStore::in_dir(&temp_rms_dir);
        if let Some(ref shared_rms) = shared_rms_dir {
            let _ = fs::create_dir_all(shared_rms);
            if shared_rms.is_dir() {
                rms_store = rms_store.with_seed_dir(shared_rms.clone());
            }
        }
        cs_rt::gfx::set_rms_store(Rc::new(RefCell::new(rms_store)));
        if !temp_rms_dir.join("ResVersion").is_file() {
            nro_game::platform::Rms::saveRMSString(
                nro_game::platform::Rms::get_RMS_ResVersion(),
                cs_rt::CsStr::from("1"),
            );
        }
        nro_game::gen::ServerListScreen::set_loadScreen(true);
        if connect_io && opts.launch.relay_port > 0 {
            nro_game::platform::ModConfig::set_OverrideLoginTimer(true);
            nro_game::gen::ServerListScreen::set_isAutoConect(false);
            nro_game::gen::ServerListScreen::set_isAutoLogin(false);
            sync_server_list_selection(&opts.launch.server_id, "127.0.0.1", opts.launch.relay_port);
        }
        apply_viewer_eco(opts.eco_mode == EcoMode::Blackout);
        let grid_on = matches!(opts.eco_mode, EcoMode::Grid | EcoMode::Lite);
        nro_game::platform::set_grid_map(grid_on);
        nro_game::gen::Char::set_isPaintAura(!grid_on);
        nro_game::gen::Char::set_isPaintAura2(!grid_on);

        let title = if opts.launch.window_title.trim().is_empty() {
            "MOD X · Auto Săn Boss (0ms Viewer)".to_string()
        } else {
            opts.launch.window_title.clone()
        };
        crate::hud::set_hud_window_meta(&title);

        Ok(Self {
            game,
            bridge,
            presenter: Win32DibPresenter::new(),
            window_title: title,
            start_hidden: opts.start_hidden,
            visible: !opts.start_hidden,
            eco_mode: opts.eco_mode,
            client_w: opts.width,
            client_h: opts.height,
            started_at: Instant::now(),
            game_zoom: opts.zoom,
            last_rms_sync_ms: 0,
            temp_rms_dir,
            shared_rms_dir,
        })
    }

    pub fn target_tick_ms(&self) -> u64 {
        if self.visible { 33 } else { 50 }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub fn set_measured_fps(&mut self, fps: u32) {
        self.bridge.measured_fps = fps;
    }

    pub fn toggle_hud(&mut self) {
        self.bridge.show_hud = !self.bridge.show_hud;
    }

    pub fn toggle_pause(&mut self) {
        self.bridge.paused = !self.bridge.paused;
        self.bridge.send_relay_pause_toggle();
    }

    pub fn cycle_eco(&mut self) {
        self.eco_mode = match self.eco_mode {
            EcoMode::Full => EcoMode::Grid,
            EcoMode::Grid => EcoMode::Blackout,
            _ => EcoMode::Full,
        };
        let blackout = self.eco_mode == EcoMode::Blackout;
        self.bridge.black_screen = blackout;
        self.game.set_eco_blackout(blackout);
        apply_viewer_eco(blackout);
        nro_game::platform::set_grid_map(matches!(self.eco_mode, EcoMode::Grid | EcoMode::Lite));
    }

    pub fn map_client_to_frame(&self, raw_x: i32, raw_y: i32) -> (i32, i32) {
        let (fw, fh) = self.game.frame_size();
        if self.client_w > 0 && self.client_h > 0 && (self.client_w != fw || self.client_h != fh) {
            let fx = (raw_x * fw / self.client_w).clamp(0, (fw - 1).max(0));
            let fy = (raw_y * fh / self.client_h).clamp(0, (fh - 1).max(0));
            return (fx, fy);
        }
        (raw_x, raw_y)
    }

    pub fn set_client_size(&mut self, w: i32, h: i32) {
        if w > 0 && h > 0 {
            self.client_w = w;
            self.client_h = h;
        }
    }

    pub fn handle_pointer_pressed(&mut self, x: i32, y: i32) {
        let (fx, fy) = self.map_client_to_frame(x, y);
        self.game.pointer_pressed(fx, fy);
    }

    pub fn handle_pointer_released(&mut self, x: i32, y: i32) {
        let (fx, fy) = self.map_client_to_frame(x, y);
        self.game.pointer_released(fx, fy);
    }

    pub fn handle_pointer_moved(&mut self, x: i32, y: i32, dragging: bool) {
        let (fx, fy) = self.map_client_to_frame(x, y);
        self.game.pointer_moved(fx, fy);
        if dragging {
            self.game.pointer_dragged(fx, fy);
        }
    }

    pub fn handle_mouse_wheel(&mut self, delta: i32) {
        self.game.mouse_wheel(delta);
    }

    pub fn handle_key_down(&mut self, vk: u32, is_repeat: bool, shift: bool) {
        self.game.win32_key_down(vk, is_repeat, shift);
    }

    pub fn handle_key_up(&mut self, vk: u32) {
        self.game.win32_key_up(vk);
    }

    pub fn clear_held_keys(&mut self) {
        self.game.clear_held_keys();
    }

    pub fn handle_char(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        let mut buf = [0u8; 4];
        self.game.text_input(ch.encode_utf8(&mut buf));
    }

    pub fn step_logic(&mut self) -> Vec<WindowCommand> {
        if !self.game.tick() {
            return vec![WindowCommand::Quit];
        }
        if !nro_game::gen::ServerListScreen::get_loadScreen() {
            let cur = nro_game::gen::GameCanvas::get_currentScreen();
            if !cur.is_null() && nro_game::gen::ServerListScreen::is_instance(&cur) {
                nro_game::gen::ServerListScreen::set_loadScreen(true);
            }
        }
        let connected = nro_game::platform::Session_ME::get_connected();
        let (quit, main_disc) = self.bridge.tick(connected);
        if main_disc {
            self.game.reset_auto_login_for_reconnect();
        }
        let now_ms = self.started_at.elapsed().as_millis() as i64;
        if self.bridge.st.in_world() && now_ms - self.last_rms_sync_ms >= 30_000 {
            self.last_rms_sync_ms = now_ms;
            persist_public_visual_cache(&self.temp_rms_dir, self.shared_rms_dir.as_deref(), self.game_zoom);
        }
        if quit {
            return vec![WindowCommand::Quit];
        }
        Vec::new()
    }

    pub fn render_and_copy(&mut self) -> (f64, f64) {
        let t0 = Instant::now();
        self.game.render();
        let paint_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = Instant::now();
        let pres = &mut self.presenter;
        self.game.with_frame_pixels(|pixels, w, h| {
            pres.copy_from_argb32(pixels, w, h);
        });
        let dib_ms = t1.elapsed().as_secs_f64() * 1000.0;
        (paint_ms, dib_ms)
    }

    pub fn step_and_render(&mut self) {
        let _ = self.step_logic();
        let _ = self.render_and_copy();
    }

    pub fn present_to_hwnd(&self, hwnd: isize) -> bool {
        self.presenter.present_hwnd(hwnd, self.client_w, self.client_h)
    }

    pub fn present_to_hdc(&self, hdc: isize, w: i32, h: i32) -> bool {
        self.presenter.present_hdc(hdc, w, h)
    }

    pub fn shutdown(&mut self) {
        self.bridge.shutdown();
        persist_public_visual_cache(&self.temp_rms_dir, self.shared_rms_dir.as_deref(), self.game_zoom);
        let _ = fs::remove_dir_all(&self.temp_rms_dir);
    }
}

pub fn run_selftest(opts: &ClientCliOptions) -> Result<String, String> {
    let mut app = ClientApp::new(opts, false)?;
    for _ in 0..8 {
        app.step_and_render();
    }
    let (w, h, non_zero) = app.game.with_frame_pixels(|pixels, w, h| {
        let nz = pixels.iter().any(|&p| (p & 0x00FF_FFFF) != 0);
        (w, h, nz)
    });
    let info_len = cs_rt::io::load_data_asset_bytes("/info").map(|b| b.len()).unwrap_or(0);
    app.shutdown();
    if info_len == 0 {
        return Err("missing /info asset".into());
    }
    if !non_zero {
        return Err("blank framebuffer during selftest".into());
    }
    Ok(format!("NRO_CLIENT_SELFTEST: PASS size={}x{} zoom={} info={}B", w, h, opts.zoom, info_len))
}
