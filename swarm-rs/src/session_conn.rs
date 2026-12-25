use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::Rng;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

use crate::accounts::AccountCred;
use crate::bot::boss_fsm::BotFsm;
use crate::bot::profile::{BossBotProfile, BossDirective};
use crate::ipc::ServerCmd;
use crate::proto::codec::{parse_key_exchange, write_frame, FrameDecoder, NroCipher, Packet};
use crate::proto::tx;
use crate::proxy::{connect_tcp, ProxyConfig};
use crate::state::SessionState;
use crate::world::shared::SharedWorld;

static ACTIVE_SESSIONS: AtomicUsize = AtomicUsize::new(0);

pub struct ActiveSessionGuard;
impl ActiveSessionGuard {
    pub fn acquire() -> (Self, usize) {
        let n = ACTIVE_SESSIONS.fetch_add(1, Ordering::Relaxed) + 1;
        (Self, n)
    }
}
impl Drop for ActiveSessionGuard {
    fn drop(&mut self) {
        ACTIVE_SESSIONS.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn adaptive_telemetry_interval() -> Duration {
    let n = ACTIVE_SESSIONS.load(Ordering::Relaxed);
    if n > 200 {
        Duration::from_millis(2500)
    } else if n > 60 {
        Duration::from_millis(1600)
    } else {
        Duration::from_millis(1000)
    }
}

pub fn is_dead_sticky_exit_err(err: &str) -> bool {
    err.contains("SOCKS5 connect rep=0x01")
        || err.contains("SOCKS5 connect rep=0x03")
        || err.contains("SOCKS5 connect rep=0x04")
        || err.contains("SOCKS5 connect rep=0x05")
        || err.contains("SOCKS5 connect rep=0x06")
        || err.contains("HTTP CONNECT failed: HTTP/1.1 502")
        || err.contains("HTTP CONNECT failed: HTTP/1.1 503")
        || err.contains("HTTP CONNECT failed: HTTP/1.1 504")
}

pub fn connect_backoff_duration(streak: u32) -> Duration {
    const BASE_SECS: [u64; 5] = [2, 4, 8, 14, 22];
    let base = BASE_SECS[(streak as usize).min(BASE_SECS.len() - 1)];
    let jitter_ms = rand::thread_rng().gen_range(0..1800u64);
    Duration::from_secs(base) + Duration::from_millis(jitter_ms)
}

pub fn preserve_login_cooldown_delay(base: Duration, login_retry_after_ms: i64, now_ms: i64) -> Duration {
    if login_retry_after_ms > now_ms {
        let rem_ms = (login_retry_after_ms - now_ms).clamp(0, 45_000) as u64;
        return base.max(Duration::from_millis(rem_ms));
    }
    base
}

pub fn is_stop_signaled(stop_rx: &mut Option<oneshot::Receiver<()>>) -> bool {
    let Some(rx) = stop_rx.as_mut() else {
        return false;
    };
    match rx.try_recv() {
        Ok(()) | Err(oneshot::error::TryRecvError::Closed) => {
            *stop_rx = None;
            true
        }
        Err(oneshot::error::TryRecvError::Empty) => false,
    }
}

pub async fn wait_world_warmup(world: &Arc<SharedWorld>, stop_rx: &mut Option<oneshot::Receiver<()>>) -> bool {
    let warm_until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < warm_until {
        let warm = world
            .meta
            .read()
            .map(|m| m.has_data && m.has_map && m.has_skill && m.has_item)
            .unwrap_or(false);
        if warm {
            return true;
        }
        if is_stop_signaled(stop_rx) {
            return false;
        }
        sleep(Duration::from_millis(150)).await;
    }
    true
}

#[derive(Clone, Debug)]
pub struct ServerEndpoint {
    pub id: String,
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub account_id: String,
    pub cred: AccountCred,
    pub server: ServerEndpoint,
    pub base_proxy: ProxyConfig,
    pub hub_port: u16,
    pub profile: BossBotProfile,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum SessionOutcome {
    StoppedByControl,
    FatalAuth(String),
    Error(String),
}

#[derive(Default)]
pub struct ViewerControl {
    pub attached: bool,
    pub want_relay: bool,
    pub privacy_mode: bool,
    pub eco_mode: String,
}

pub struct LiveConn {
    stream: TcpStream,
    cipher: NroCipher,
    decoder: FrameDecoder,
    read_tmp: [u8; 2048],
}

impl LiveConn {
    pub async fn connect_and_handshake(
        proxy: &ProxyConfig,
        server: &ServerEndpoint,
        info_blob: &[u8],
    ) -> std::io::Result<Self> {
        let mut stream = connect_tcp(proxy, &server.host, server.port, Duration::from_secs(14)).await?;
        let mut cipher = NroCipher::default();
        let mut decoder = FrameDecoder::new();
        let mut read_tmp = [0u8; 2048];

        let key_req = tx::get_session_key();
        write_frame(&mut stream, &mut cipher, key_req.cmd, &key_req.data).await?;

        let deadline = Instant::now() + Duration::from_secs(12);
        let key_pkt = loop {
            if let Some(p) = decoder.next_packet(&mut cipher)? {
                break p;
            }
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "key exchange timeout"));
            }
            let n = timeout(rem, stream.read(&mut read_tmp))
                .await
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "key exchange timeout"))??;
            if n == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof before key"));
            }
            decoder.push(&read_tmp[..n]);
        };
        if key_pkt.cmd != -27 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("expected -27, got {}", key_pkt.cmd),
            ));
        }
        let _ = parse_key_exchange(&key_pkt.data, &mut cipher)?;

        let ct = tx::set_client_type(info_blob);
        write_frame(&mut stream, &mut cipher, ct.cmd, &ct.data).await?;
        Ok(Self { stream, cipher, decoder, read_tmp })
    }

    pub fn set_keep_visual_cmds(&mut self, keep: bool) {
        self.decoder.set_keep_visual_cmds(keep);
    }

    pub async fn send(&mut self, pkt: &Packet) -> std::io::Result<()> {
        timeout(
            Duration::from_secs(6),
            write_frame(&mut self.stream, &mut self.cipher, pkt.cmd, &pkt.data),
        )
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "write frame timeout"))?
    }

    pub async fn send_all(&mut self, pkts: &[Packet]) -> std::io::Result<()> {
        for p in pkts {
            self.send(p).await?;
        }
        Ok(())
    }

    pub async fn recv_timeout(&mut self, dur: Duration) -> std::io::Result<Option<Packet>> {
        if let Some(p) = self.decoder.next_packet(&mut self.cipher)? {
            return Ok(Some(p));
        }
        let deadline = Instant::now() + dur;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Ok(None);
            }
            match timeout(rem, self.stream.read(&mut self.read_tmp)).await {
                Ok(Ok(0)) => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "server closed")),
                Ok(Ok(n)) => {
                    self.decoder.push(&self.read_tmp[..n]);
                    if let Some(p) = self.decoder.next_packet(&mut self.cipher)? {
                        return Ok(Some(p));
                    }
                }
                Ok(Err(e)) => return Err(e),
                Err(_) => return Ok(None),
            }
        }
    }
}

pub fn classify_dialog(text: &str) -> Option<&'static str> {
    let low = crate::text::fold_vi(text);
    if low.contains("khongdung")
        || low.contains("saimatkhau")
        || low.contains("saipass")
        || low.contains("taikhoankhongtontai")
        || low.contains("bikhoa")
        || low.contains("khoataikhoan")
    {
        return Some("fatal_auth");
    }
    if low.contains("baotri") || low.contains("maintenance") {
        return Some("maintenance");
    }
    None
}

pub async fn apply_server_cmd(
    cmd: ServerCmd,
    fsm: &mut BotFsm,
    st: &mut SessionState,
    world: &Arc<SharedWorld>,
    conn: &mut LiveConn,
    now_ms: i64,
    viewer: &mut ViewerControl,
) -> bool {
    match cmd.cmd.as_str() {
        "exit" => return true,
        "boss_directive" => {
            if let Ok(dir) = serde_json::from_value::<BossDirective>(cmd.data) {
                fsm.set_directive(dir, st, now_ms);
            }
        }
        "config_sync" => {
            if let Ok(p) = serde_json::from_value::<BossBotProfile>(cmd.data) {
                fsm.profile = p;
            }
        }
        "set_privacy" => {
            if let Some(en) = cmd.data.get("enabled").and_then(|v| v.as_bool()) {
                viewer.privacy_mode = en;
            }
        }
        "set_eco_mode" => {
            if let Some(m) = cmd.data.get("mode").and_then(|v| v.as_str()) {
                viewer.eco_mode = m.trim().to_ascii_lowercase();
            }
        }
        "open_live_relay" => {
            viewer.want_relay = true;
        }
        "captcha_answer" => {
            if let Some(ans) = cmd.data.get("answer").and_then(|v| v.as_str()) {
                let ans = ans.trim();
                let seq = st.captcha_seq;
                if seq > 0 && !ans.is_empty() {
                    st.captcha_answer_started_seq = seq;
                }
                for ch in ans.chars() {
                    let _ = conn.send(&tx::mob_captcha_char(ch)).await;
                    sleep(Duration::from_millis(150)).await;
                }
                if seq > 0 && st.captcha_seq == seq && !ans.is_empty() {
                    st.captcha_answer_sent_seq = seq;
                }
            }
        }
        "viewer_req_assets" => {
            conn.set_keep_visual_cmds(true);
            if let Some(mobs) = cmd.data.get("mobs").and_then(|v| v.as_array()) {
                for id_v in mobs.iter().take(6) {
                    if let Some(mid) = id_v.as_i64() {
                        let tpl = mid as i16;
                        if tpl >= 0 && !world.has_rms_cache(&format!("1MobMeta_{}", tpl)) {
                            let _ = conn.send(&tx::request_mob_template(tpl)).await;
                        }
                    }
                }
            }
            if let Some(icons) = cmd.data.get("icons").and_then(|v| v.as_array()) {
                for id_v in icons.iter().take(8) {
                    if let Some(iid) = id_v.as_i64() {
                        let icon_id = iid as i32;
                        if icon_id >= 0 && !world.has_rms_cache(&format!("1Small{}", icon_id)) {
                            let _ = conn.send(&tx::request_icon(icon_id)).await;
                        }
                    }
                }
            }
        }
        _ => {}
    }
    false
}
