# Spec: MOD X · Auto Săn Boss & Kẹp Khu Pro (`auto-san-boss`)

- **Trạng thái:** `da-chot`
- **Thư mục đích:** `auto-san-boss/`
- **Kiến trúc nền:** 100% Pure Rust 1.77.2 (`msvcrt.dll` Win Server 2012 R2 → Win 11) — 3-crate workspace:
  - `qltk-rs` → `ModX_HTeam_AutoSanBoss.exe` (Web QLTK `:20369`, Hub TCP `:20368`, Fleet Boss Coordinator, Store/Vault, Proxy, Captcha, Telegram Notify, Win32 Tray)
  - `swarm-rs` → `game\nro-swarm.exe` (Headless IOCP TeaMobi v250 Swarm + Unified Master 0ms Relay Server + Raw `cmd=93` Socket Listener + Xmap + BossEngine)
  - `client-rs` → `game\nro-client.exe` (30 FPS Win32 GDI `--relay` viewer gắn/gỡ 0ms không mất khu)
- **Clean-Room:** 100% sạch, không chứa khung xương bên thứ ba, chỉ lấy đặc tả giao thức v250 thật và dùng chung crate nội bộ `../../Client-Game nro/nro-client-rs/crates/*`.

## 1. Hợp Đồng 3 Tầng (UI ↔ QLTK Coordinator ↔ Swarm Bot)
- **Cổng riêng không trùng:** Web QLTK `127.0.0.1:20369`, Hub NDJSON TCP `127.0.0.1:20368`.
- **Account Roles (`role`):**
  - `worker` (mặc định): dò khu, kẹp khu, dự bị vòng ngoài, hội đồng đấm boss.
  - `vip`: Acc Chính chạy trong tool — tự động bay vào khu đã khóa để ăn Boss / kết liễu Last-Hit.
  - `scout`: Acc nhẹ đứng yên nghe sóng `cmd=93` trên từng server (không bắt buộc; mọi acc online đều nghe `cmd=93`).
- **4 Chế độ vận hành (`settings.operation_mode`):**
  - `lock` — **Kẹp Full Khu (Chống Phá Mọi Boss / Mọi Map & Khu)**
  - `fight` — **Gom Quân Đấm Boss (Hội Đồng + Tùy chọn Nhường Last-Hit <= X% HP)**
  - `radar` — **Chỉ Dò & Báo Radar Live (1 bấm chuyển Kẹp/Đấm)**
- **Lệnh Coordinator → Swarm (`boss_directive`):**
  - `IdleWait { wait_map_id }` — đứng map chờ, nghe `cmd=93`, 0 spam gói đổi khu.
  - `SweepZones { hunt_id, map_id, zones: Vec<i8>, target_names: Vec<String>, group_id }` — chia dải khu quét song song.
  - `LockZone { camp_id, map_id, zone_id, target_names, keep_safe_corner, use_shield, eat_bean }` — giữ khu né agro, cấm đánh Boss, báo `zone_roster` & `boss_sighting` & `boss_cleared`.
  - `StandbyReserve { camp_id, map_id, avoid_zone_id }` — đứng trực khu kề bên cùng map, sẵn sàng nhảy `cmd=21` vào trám slot < 1s.
  - `YieldSlot { camp_id, map_id, avoid_zone_id, until_ms }` — nhả 1 slot cho VIP vào (tự nhảy sang khu kề bên).
  - `FightBoss { camp_id, map_id, zone_id, target_names, stop_hp_pct, auto_loot, skill_ids, use_buffs }` — hội đồng đấm Boss, dừng đấm nếu `hp_pct <= stop_hp_pct` (khi `stop_hp_pct > 0` và `role != vip`), nhặt đồ khi Boss chết.
- **Sự kiện Swarm → Coordinator:**
  - `boss_notify { server, raw_msg, kind: "spawn"|"kill", boss_name, map_name, map_id, zone_hint }` (ngay khi `cmd=93` chạm socket, 0ms chờ `ll_iet`).
  - `zone_scan_result { hunt_id, map_id, zone_id, status: "found"|"empty"|"full", bosses: [{char_id, name, hp, max_hp, x, y}], num_players, max_players }`.
  - `boss_status { camp_id, map_id, zone_id, bosses: [...], num_players, max_players, vip_present: Vec<String>, others_count }`.
  - `boss_cleared { camp_id, map_id, zone_id }` (khi mất Boss mục tiêu liên tục `>= 3.5s` sau grace `2.5s` lúc vào khu).
  - `map_unreachable { map_id, required_task_id, current_task_id }` (fail-fast acc chưa qua NV Nappa/Tương Lai/Cold).

## 2. Dữ Liệu Thật & Phân Biệt Trùng Tên (Ground-Truth Only)
- **Tách rành mạch TDST (cùng 5 tên `Số 4`, `Số 3`, `Số 2`, `Số 1`, `Tiểu Đội Trưởng`):**
  - `tdst_fide` (NV Nappa/Fide): **`map_id ∈ {79, 82, 83}`** (`Núi khỉ đỏ`, `Núi khỉ đen`, `Hang khỉ đen`).
  - `tdst_namec` (Săn Hồng Ngọc Namếc): **`map_id ∈ {10, 11, 12, 25, 31, 32, 33, 34, 43}`**.
- **Khóa 2 bẫy trùng tên map `cmd=93` (đối chiếu `ModBoss.java:700-725` & `maps.js`):**
  1. `"Trạm tàu vũ trụ"` (`24`/`25`/`26`): gặp boss `Số 1..4` / `Tiểu đội trưởng` → ép **`25` (Namếc)**, cấm rơi về `24`.
  2. `"Vách núi Moori"` (`40`/`43`): bỏ qua `39, 40, 155` khi tra tên → lấy **`43`**.
- **Nhóm Boss chuẩn (SSOT 1 bảng dùng chung Rust ↔ UI):**
  - `tdst_fide`, `tdst_namec`, `fide`, `kuku_rambo`, `android_19_20`, `pic_poc_kk`, `android_13_15`, `xen`, `black_goku`, `cooler`, `broly`, `custom` (người dùng tự thêm `name_patterns`, `map_ids`, `require_notify`, `scan_interval_sec`).
- **Gói mạng TeaMobi v250 đã xác minh:**
  - `cmd=93` (`0x5d`): `[string msg]` (bỏ `!` đầu dòng), đọc trực tiếp ở `proto/rx.rs`.
  - `cmd=29`: xin danh sách khu (`z.zone_id, z.num_players, z.max_players`); `cmd=21`: đổi khu.
  - `cmd=-60`: `attack_char(boss_char_id, cdir)`; `skill_type==4`: `new_skill_not_focus`.
  - Boss thật: `type_pk == 5 && !is_die && hp > 0` trừ `is_benign_type_pk5` (`Ăn trộm`, `Xinbato`, `Ở dơ`, `Trọng tài`, `Ông già Noel`, `Lân con`, `Thỏ ngọc`, `Người tuyết`, `Bí ma`, `max_hp <= 5000`).

## 3. State Machine Chống Vòng Lặp & Chống Phá Khu
- **4 lớp chống vòng lặp vô tận:**
  1. Kill-feed `cmd=93` hủy `hunt` đang dò mù (không hủy chiến dịch đã có mắt thật thấy Boss sống).
  2. Bitmap khu mỗi `hunt_id` (`Pending -> Assigned -> Empty | Full | Found`): quét hết `MAX_SWEEP_PASSES` (mặc định `1`) hoặc quá `hunt_ttl_sec` (mặc định `60s`) → đóng `hunt`.
  3. Mắt thật `boss_cleared` (`>= 3.5s` không thấy Boss) + `phase_grace_sec` (mặc định `15s` giữ khu cho chuỗi đổi pha TDST/Fide/Xên) → giải tán sạch.
  4. Boss tự setup không `cmd=93`: chu kỳ `Quét 1 vòng → Nghỉ scan_interval_sec (mặc định 90s)`.
- **Kẹp Full Khu chống phá & Vòng Dự Bị `<1s`:**
  - `target_inside = max_players - missing_vip_slots` (nếu `missing_vip_slots == 0` thì khóa cứng `max_players`).
  - Acc `inside` ≤ `target_inside`; acc dư (`standby`) đứng khu kề bên cùng map; hễ `inside` rớt acc (chết/disconnect/rời khu) → Coordinator chọn ngay 1 `standby` gửi `LockZone` trong `<200ms`.
  - Nút `Nhả 1 Slot (15s)`: chuyển 1 acc `inside` sang `YieldSlot` trong 15s (hủy sớm khi thấy VIP vào, hết 15s không thấy VIP thì tự nhảy lại khóa).
  - Xmap gate: `MapGraph::find_path_with_task` (Nappa `>=22`, Tương Lai `>=25`, Cold `>=31`); acc thiếu NV báo `map_unreachable` thay vì loop kẹt.

## 4. Tiêu Chí Hội Tụ 3 Tầng
- **T1 (Unit / DST):** Test parser `cmd=93` (spawn + kill + bẫy `Trạm tàu vũ trụ -> 25`, `Vách núi Moori -> 43`, phân biệt `tdst_fide` vs `tdst_namec`), test bitmap sweep 0 vòng lặp vô tận, test `BossCoordinator` (Kẹp Full Khu + VIP xuất hiện khóa `15/15` + Nhả 1 Slot + Dự bị lấp lỗ khi clone chết + Đấm Boss nhường Last-Hit `<=5%` + Phase grace), test `checksize.exe .` (`0 FAIL`, mọi file `<=800` dòng).
- **T2 (Build / Binary / E2E Fake Server):** `build.bat` PASS (`cargo +1.77.2 test --workspace` + release 3 EXE Win2012R2 `msvcrt.dll` clean), `nro-client --selftest` & `--smoke-window-ms`, `ModX_HTeam_AutoSanBoss --smoke`, Fake TCP NRO v250 E2E test thật 2+ acc.
- **T3 (Live):** Browser UI audit 3 độ phân giải (`1920×1080`, `1360×840`, `980×720`, Dark + Light, `0px` lệch biên, `0` JS errors) + chạy live trên server NRO thật (isolated `%TEMP%`, 0-spend locked) kiểm nhận gói `cmd=93`, vào khu kẹp/quét, `Hiện ⇄ Ẩn 0ms` giữ nguyên khu, tắt sạch `0` tiến trình sót.
