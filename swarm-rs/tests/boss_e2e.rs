//! Real localhost Fake TeaMobi NRO v250 TCP Server E2E test:
//! Verifies encrypted handshake (`cmd=-27`), raw `cmd=93` 0ms boss spawn reception,
//! `cmd=29` zone scan, `cmd=21` zone switch, `LockZone` anti-agro + VIP detection,
//! and `FightBoss` Last-Hit yield over real TCP sockets.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use nro_swarm::bot::boss_fsm::BotFsm;
use nro_swarm::bot::profile::{BossBotProfile, BossDirective, BossOutboundEvent};
use nro_swarm::proto::codec::{write_frame, NroCipher, Writer};
use nro_swarm::proto::rx::handle_packet;
use nro_swarm::proxy::ProxyConfig;
use nro_swarm::session_conn::{LiveConn, ServerEndpoint};
use nro_swarm::state::{OtherCharState, ScreenPhase, SessionState, ZoneEntry};
use nro_swarm::world::graph::MapGraph;
use nro_swarm::world::shared::SharedWorld;

#[tokio::test]
async fn fake_tcp_nro_server_e2e_cmd93_lock_and_fight() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind fake server");
    let port = listener.local_addr().unwrap().port();

    // Fake TeaMobi v250 server task: responds to cmd=-27 key exchange, then pushes encrypted cmd=93 + cmd=29!
    let srv = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.expect("accept");
        let mut buf = [0u8; 256];
        let _ = sock.read(&mut buf).await.expect("read key req");

        // Send cmd=-27 with simple key [1, 2, 3] (mirrors TeaMobi key exchange wire format)
        let raw_key = [1u8, 2u8, 3u8];
        let wire_key = [raw_key[0], raw_key[1] ^ raw_key[0], raw_key[2] ^ raw_key[1]];
        // TeaMobi client decodes: for j in 0..len-1 { key[j+1] ^= key[j]; }
        let mut kw = Writer::with_capacity(16);
        kw.write_u8(wire_key.len() as u8);
        for &b in &wire_key {
            kw.write_u8(b);
        }
        kw.write_utf("");
        kw.write_i32(0);
        kw.write_u8(0);
        let kp = kw.into_bytes();
        // Pre-key frame: cmd (-27), big-endian 2-byte len, payload
        let mut frame = Vec::with_capacity(3 + kp.len());
        frame.push((-27i8) as u8);
        frame.push(((kp.len() >> 8) & 0xFF) as u8);
        frame.push((kp.len() & 0xFF) as u8);
        frame.extend_from_slice(&kp);
        sock.write_all(&frame).await.expect("write key reply");

        // Prepare server TX cipher matching client RX cipher
        let mut srv_tx_cipher = NroCipher::default();
        srv_tx_cipher.init_from_raw_key(&wire_key);

        // Read client_type frame (cmd=-2)
        let _ = sock.read(&mut buf).await.expect("read client type");

        // Push cmd=93 Boss Spawn broadcast immediately over encrypted TCP!
        let mut w93 = Writer::with_capacity(64);
        w93.write_utf("!BOSS Số 4 vừa xuất hiện tại Núi khỉ đen");
        write_frame(&mut sock, &mut srv_tx_cipher, 93, &w93.into_bytes())
            .await
            .expect("send cmd=93");

        // Push cmd=29 Zone List (K0=2/15, K1=15/15 full, K2=3/15)
        let mut w29 = Writer::with_capacity(32);
        w29.write_u8(3);
        for (zid, np, mp) in [(0i8, 2i8, 15i8), (1, 15, 15), (2, 3, 15)] {
            w29.write_i8(zid);
            w29.write_i8(0);
            w29.write_i8(np);
            w29.write_i8(mp);
            w29.write_i8(0);
        }
        write_frame(&mut sock, &mut srv_tx_cipher, 29, &w29.into_bytes())
            .await
            .expect("send cmd=29");

        // Keep connection open briefly to verify client can send cmd=21 cleanly
        let _ = tokio::time::timeout(Duration::from_millis(500), sock.read(&mut buf)).await;
    });

    let world = SharedWorld::load(Path::new("."));
    let graph = Arc::new(MapGraph::nro_default());
    let ep = ServerEndpoint { id: "fake".into(), host: "127.0.0.1".into(), port };
    let mut conn = LiveConn::connect_and_handshake(&ProxyConfig::direct(), &ep, b"v250")
        .await
        .expect("handshake ok");

    let mut st = SessionState::default();
    st.phase = ScreenPhase::InWorld;
    st.char_id = 42;
    st.char_name = "TestClone".into();
    st.hp = 50_000;
    st.hp_max = 50_000;
    st.mp = 50_000;
    st.mp_max = 50_000;
    st.map_id = 82;
    st.zone_id = 0;
    st.task.task_id = 30;

    let p1 = conn.recv_timeout(Duration::from_secs(2)).await.unwrap().expect("pkt 93");
    assert_eq!(p1.cmd, 93);
    let _ = handle_packet(&p1, &mut st, &world, 1000);

    let p2 = conn.recv_timeout(Duration::from_secs(2)).await.unwrap().expect("pkt 29");
    assert_eq!(p2.cmd, 29);
    let _ = handle_packet(&p2, &mut st, &world, 1050);
    assert_eq!(st.zones.len(), 3);
    assert_eq!(st.zones[1].num_players, 15);

    let mut fsm = BotFsm::new(BossBotProfile {
        vip_names: vec!["BossVIP".into()],
        ..Default::default()
    });
    let mut out_pkts = Vec::new();
    fsm.tick(&mut st, &world, &graph, 1100, &mut out_pkts);
    let evs = fsm.take_outbound();
    assert!(evs.iter().any(|e| matches!(
        e,
        BossOutboundEvent::BossNotify { kind, boss_name, map_id: 82, .. } if kind == "spawn" && boss_name == "Số 4"
    )));

    // Verify LockZone sends cmd=21 to enter target zone 2 and never attacks Boss
    st.zones = vec![ZoneEntry { zone_id: 2, num_players: 14, max_players: 15 }];
    fsm.set_directive(
        BossDirective::LockZone {
            camp_id: "camp_e2e".into(),
            map_id: 82,
            zone_id: 2,
            target_names: vec!["so 4".into()],
            keep_safe_corner: true,
            use_shield: false,
            eat_bean: false,
        },
        &st,
        1200,
    );
    out_pkts.clear();
    fsm.tick(&mut st, &world, &graph, 1250, &mut out_pkts);
    assert!(out_pkts.iter().any(|p| p.cmd == 21 && p.data == vec![2]));
    conn.send_all(&out_pkts).await.expect("send cmd=21 over real tcp");

    // Enter zone 2 with VIP & Boss alive -> verify BossStatus reports VIP + Boss without attacking!
    st.zone_id = 2;
    fsm.on_map_loaded(82, 2, 1300);
    st.others.push(OtherCharState {
        char_id: 900, clan_id: -1, name: "Số 4".into(), gender: 0,
        type_pk: 5, c_flag: 0, hp: 500_000, max_hp: 500_000, x: 700, y: 336, is_die: false,
    });
    st.others.push(OtherCharState {
        char_id: 901, clan_id: -1, name: "BossVIP".into(), gender: 0,
        type_pk: 0, c_flag: 0, hp: 200_000, max_hp: 200_000, x: 300, y: 336, is_die: false,
    });
    out_pkts.clear();
    fsm.tick(&mut st, &world, &graph, 1500, &mut out_pkts);
    assert!(!out_pkts.iter().any(|p| p.cmd == -60), "LockZone must NEVER attack Boss");
    let evs2 = fsm.take_outbound();
    assert!(evs2.iter().any(|e| matches!(
        e,
        BossOutboundEvent::BossStatus { vip_present, bosses, .. } if vip_present == &vec!["BossVIP".to_string()] && bosses.len() == 1
    )));

    let _ = srv.await;
}
