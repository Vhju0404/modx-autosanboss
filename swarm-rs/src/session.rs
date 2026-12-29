use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::Rng;
use tokio::sync::oneshot;
use tokio::time::sleep;

use crate::bot::boss_fsm::BotFsm;
use crate::ipc::HubBridge;
use crate::proto::rx::handle_packet;
use crate::proto::tx;
use crate::relay::{drive_session_relay, on_server_rx, LiveRelayServer, SessionRelayCache};
use crate::session_conn::{
    adaptive_telemetry_interval, apply_server_cmd, classify_dialog, connect_backoff_duration,
    is_dead_sticky_exit_err, is_stop_signaled, preserve_login_cooldown_delay, wait_world_warmup,
    ActiveSessionGuard, LiveConn, SessionConfig, SessionOutcome, ViewerControl,
};
use crate::state::{ScreenPhase, SessionState};
use crate::world::graph::MapGraph;
use crate::world::shared::SharedWorld;

fn now_ms_since(start: Instant) -> i64 {
    start.elapsed().as_millis() as i64
}

const STICKY_ROTATE_AFTER_FAILS: u32 = 3;

pub async fn run_boss_session(
    cfg: &SessionConfig,
    world: Arc<SharedWorld>,
    graph: Arc<MapGraph>,
    mut stop_rx: Option<oneshot::Receiver<()>>,
) -> SessionOutcome {
    let (_guard, active_idx) = ActiveSessionGuard::acquire();
    let mut bridge = if cfg.hub_port > 0 {
        Some(HubBridge::spawn(
            cfg.hub_port,
            cfg.account_id.clone(),
            cfg.cred.username.clone(),
        ))
    } else {
        None
    };

    if active_idx > 1 && !wait_world_warmup(&world, &mut stop_rx).await {
        return SessionOutcome::StoppedByControl;
    }

    let mut fsm = BotFsm::new(cfg.profile.clone());
    let mut viewer = ViewerControl {
        eco_mode: cfg.profile.eco_mode.clone(),
        ..Default::default()
    };
    let mut connect_fail_streak: u32 = 0;
    let mut sticky_fail_streak: u32 = 0;
    let mut cur_proxy = cfg.base_proxy.resolve_initial_sticky();
    let mut attempt: u32 = 0;

    loop {
        if is_stop_signaled(&mut stop_rx) {
            return SessionOutcome::StoppedByControl;
        }
        attempt = attempt.saturating_add(1);
        let started = Instant::now();
        let mut st = SessionState::default();
        let mut relay_cache = SessionRelayCache::default();
        let mut live_relay: Option<LiveRelayServer> = None;

        if let Some(ref b) = bridge {
            b.send_login_heartbeat(&format!("Đang kết nối {} (#{})...", cfg.server.id, attempt));
        }

        let mut conn = match LiveConn::connect_and_handshake(&cur_proxy, &cfg.server, &world.info_blob).await {
            Ok(c) => {
                connect_fail_streak = 0;
                sticky_fail_streak = 0;
                c
            }
            Err(e) => {
                let err_s = e.to_string();
                connect_fail_streak = connect_fail_streak.saturating_add(1);
                sticky_fail_streak = sticky_fail_streak.saturating_add(1);
                let dead_exit = is_dead_sticky_exit_err(&err_s);
                let mut wait = connect_backoff_duration(connect_fail_streak);
                if dead_exit {
                    cur_proxy = cfg.base_proxy.with_session_id(&crate::proxy::random_session_id());
                    sticky_fail_streak = 0;
                    wait = Duration::from_secs(4)
                        + Duration::from_millis(rand::thread_rng().gen_range(0..2000u64));
                } else if sticky_fail_streak >= STICKY_ROTATE_AFTER_FAILS {
                    cur_proxy = cfg.base_proxy.with_session_id(&crate::proxy::random_session_id());
                    sticky_fail_streak = 0;
                }
                if let Some(ref b) = bridge {
                    b.send_login_heartbeat(&format!("Lỗi kết nối ({}) — thử lại {}s", err_s, wait.as_secs()));
                }
                if sleep_or_stop(wait, &mut stop_rx).await {
                    return SessionOutcome::StoppedByControl;
                }
                continue;
            }
        };

        // Login
        st.phase = ScreenPhase::LoggingIn;
        if conn
            .send(&tx::login(&cfg.cred.username, &cfg.cred.password))
            .await
            .is_err()
        {
            if sleep_or_stop(Duration::from_secs(3), &mut stop_rx).await {
                return SessionOutcome::StoppedByControl;
            }
            continue;
        }

        let mut last_tick_at = Instant::now();
        let mut last_tel_at = Instant::now() - Duration::from_secs(10);
        let mut last_hb_at = Instant::now();
        let mut last_map_seq: u64 = 0;
        let mut last_captcha_sent_seq: u64 = 0;
        let mut login_sent_at = Instant::now();
        let mut fatal_auth: Option<String> = None;

        'session: loop {
            if is_stop_signaled(&mut stop_rx) {
                return SessionOutcome::StoppedByControl;
            }

            let now_ms = now_ms_since(started);

            // Drain Hub commands
            if let Some(ref mut b) = bridge {
                while let Some(cmd) = b.try_recv_cmd() {
                    if apply_server_cmd(cmd, &mut fsm, &mut st, &world, &mut conn, now_ms, &mut viewer).await {
                        return SessionOutcome::StoppedByControl;
                    }
                }
            }

            // Resend login after `cmd=122` countdown while keeping TCP socket open!
            if st.phase != ScreenPhase::InWorld
                && st.login_retry_after_ms > 0
                && now_ms >= st.login_retry_after_ms
            {
                st.login_retry_after_ms = 0;
                login_sent_at = Instant::now();
                if conn
                    .send(&tx::login(&cfg.cred.username, &cfg.cred.password))
                    .await
                    .is_err()
                {
                    break 'session;
                }
            }

            // Receive packets up to 35ms
            match conn.recv_timeout(Duration::from_millis(35)).await {
                Ok(Some(pkt)) => {
                    on_server_rx(&pkt, &world, &mut relay_cache, &mut live_relay, st.char_id);
                    let replies = handle_packet(&pkt, &mut st, &world, now_ms);
                    if !replies.is_empty() && conn.send_all(&replies).await.is_err() {
                        break 'session;
                    }
                    if st.map_seq != last_map_seq && st.in_world() {
                        last_map_seq = st.map_seq;
                        fsm.on_map_loaded(st.map_id, st.zone_id, now_ms);
                        if let Some(ref mut r) = live_relay {
                            r.send_sync(&st, &fsm, viewer.privacy_mode, true);
                        }
                    }
                    // Check fatal auth dialogs only while pre-world
                    if !st.pending_dialog_queue.is_empty() {
                        let dialogs = std::mem::take(&mut st.pending_dialog_queue);
                        for d in dialogs {
                            if !st.in_world() {
                                if let Some("fatal_auth") = classify_dialog(&d) {
                                    fatal_auth = Some(d);
                                    break 'session;
                                }
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(_) => break 'session,
            }

            // Captcha push to Hub
            if let Some(ref cap) = st.captcha {
                if cap.seq != last_captcha_sent_seq {
                    last_captcha_sent_seq = cap.seq;
                    if let Some(ref b) = bridge {
                        b.send_captcha(&cap.seq.to_string(), &cap.png_bytes, &cap.challenge);
                    }
                }
            }

            // Pre-world timeout guard (60s without InWorld and without active cmd=122)
            if !st.in_world()
                && st.login_retry_after_ms == 0
                && login_sent_at.elapsed() > Duration::from_secs(60)
            {
                break 'session;
            }

            // FSM tick (every 100ms)
            if last_tick_at.elapsed() >= Duration::from_millis(100) {
                last_tick_at = Instant::now();
                let mut out_pkts = Vec::new();
                fsm.tick(&mut st, &world, &graph, now_ms, &mut out_pkts);
                if !out_pkts.is_empty() && conn.send_all(&out_pkts).await.is_err() {
                    break 'session;
                }
                if let Some(ref b) = bridge {
                    for ev in fsm.take_outbound() {
                        b.send_boss_event(ev);
                    }
                }
            }

            // Drive Unified Master 0ms live relay
            if !drive_session_relay(
                &mut live_relay,
                &mut viewer,
                &mut conn,
                bridge.as_ref(),
                &world,
                &relay_cache,
                &mut st,
                &mut fsm,
            )
            .await
            {
                break 'session;
            }

            // Telemetry & pre-world heartbeat
            if st.in_world() && last_tel_at.elapsed() >= adaptive_telemetry_interval() {
                last_tel_at = Instant::now();
                if let Some(ref b) = bridge {
                    b.send_telemetry(&st, &fsm, &world, now_ms);
                }
            } else if !st.in_world() && last_hb_at.elapsed() >= Duration::from_secs(5) {
                last_hb_at = Instant::now();
                if let Some(ref b) = bridge {
                    let msg = st
                        .last_dialog
                        .clone()
                        .unwrap_or_else(|| format!("Đang đăng nhập ({:?})...", st.phase));
                    b.send_login_heartbeat(&msg);
                }
            }
        }

        // Notify QLTK if live relay was active so viewer auto-reattaches after reconnect!
        if live_relay.is_some() {
            if let Some(ref b) = bridge {
                b.send_event("relay_reconnecting", "");
            }
            drop(live_relay);
        }

        if let Some(reason) = fatal_auth {
            if let Some(ref b) = bridge {
                b.send_event("fatal_auth", &reason);
            }
            return SessionOutcome::FatalAuth(reason);
        }

        let now_ms = now_ms_since(started);
        let delay = preserve_login_cooldown_delay(Duration::from_secs(3), st.login_retry_after_ms, now_ms);
        if sleep_or_stop(delay, &mut stop_rx).await {
            return SessionOutcome::StoppedByControl;
        }
    }
}

async fn sleep_or_stop(dur: Duration, stop_rx: &mut Option<oneshot::Receiver<()>>) -> bool {
    let Some(rx) = stop_rx.as_mut() else {
        sleep(dur).await;
        return false;
    };
    tokio::select! {
        _ = sleep(dur) => false,
        _ = rx => {
            *stop_rx = None;
            true
        }
    }
}
