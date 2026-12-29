# MOD X · Auto Săn Boss & Kẹp Khu Pro (`v1.0.2-test`)

> **Bản Test Công Khai (100% Pure Rust · Clean-Room Open Source · 0 .NET · 0 Unity · Win Server 2012 R2 → Win 11)**

## Kiến trúc 3-crate Pure Rust
- **`qltk-rs/`** (`ModX_HTeam_AutoSanBoss.exe`, ~2.2 MB): Web QLTK (`http://127.0.0.1:20369`), Hub TCP (`127.0.0.1:20368`), Fleet `BossCoordinator`, kho mã hóa AES-256-GCM cục bộ, Proxy Xoay/Tĩnh, Captcha AI, Telegram, Win32 System Tray.
- **`swarm-rs/`** (`game/nro-swarm.exe`, ~1.4 MB): Lõi chạy ẩn IOCP TeaMobi v250 (~2 MB RAM/acc), nghe gói `cmd=93` trực tiếp tầng TCP (0ms trễ dòng chữ chạy), Unified Master 0ms Relay Server, Xmap Tele 1 phát + `ground_guard` + `BossFsm`.
- **`client-rs/`** (`game/nro-client.exe`, ~7.8 MB): Cửa sổ game thuần Rust 30 FPS `--relay`, chuyển **`Ẩn ⇄ Hiện 0ms`** không rớt kết nối, không mất slot khu, ghim tọa độ chống rơi xuyên sàn mỗi khung hình.

## Tính năng chính (Bản Test `v1.0.2-test`)
1. **Xmap Tele 1 Phát Qua Map (~0.8–1.0s/map) & Khóa Chống Chui Lòng Đất 3 Lớp (mới v1.0.2):** Bốc chuẩn cơ chế tele cổng tức thời 1 phát (3-shot settle khi không TĐLT, 1-shot khi có TĐLT/gần `<50px`, tự hạ BFS sau 2 lượt nếu map đặc thù, sửa cổng rời nhà `M21..23` gửi `-23` chuẩn `Char.cs:2443`), kết hợp 3 lớp chống chui lòng đất thực chiến: `ground_guard.rs` loại đáy biên `0x200e` & đá chìm `0xe`, Relay khớp đúng `req_map_id` cấm đè lưới map cũ khi qua map live, và `pin_bot_visual_position` ghim trọng lực 30 FPS trên `nro-client.exe`.
2. **Camp Sẵn Map & Tách Khu (Pre-Camp 0ms):** Chọn sẵn 1–16 map (1 bấm chọn nhanh 3 Map TDST Fide `79, 82, 83`, TDST Namếc, Fide `M80`, Tương Lai, Cold...), dàn acc rảnh tự chia đều ra các map và **mỗi acc đứng 1 khu riêng (`K0, K1, K2...`)**. Hễ mắt camp nào thấy Boss xuất hiện trong khu là **dồn cả dàn về ngay ở 0ms** (không phải chờ thông báo `cmd=93` chạy chậm); nếu `cmd=93` báo Boss ở khu khác cùng map thì acc đang camp đúng map đó ưu tiên đổi khu `cmd=21` `<1s` (không chạy lại Xmap). Xong Boss tự tản về vị trí camp tách khu cũ.
2. **Bắt thông báo Boss `cmd=93` tầng socket (0ms):** Không chờ hàng đợi chữ chạy `ll_iet` dưới game.
3. **Phân biệt rành mạch TDST Fide/Nappa vs TDST Namếc:** Tách 2 tập `map_id` không giao nhau (`{79, 82, 83}` vs `{10, 11, 12, 25, 31, 32, 33, 34, 43}`), khóa 2 bẫy trùng tên map (`Trạm tàu vũ trụ → M25`, `Vách núi Moori → M43`), đồng thời vá triệt để 2 lỗi Xmap thực chiến: **NPC Cui (`19→68`) khi acc đang NV Kuku** (chọn đúng `"Đồng ý"`, không bấm nhầm `"Từ chối"` hay tốn 5 ngọc) và **lọc menu NPC cũ sót lại (`stale menu guard`)**.
4. **Mode 1 — Kẹp Full Khu chống phá (mọi Boss, mọi Map & Khu):** Chừa slot VIP, VIP vào tự khóa cứng `15/15`, clone dự bị đứng khu kề bên trám lỗ `<1s`, nút **`Nhả 1 Slot (15s)`**, đứng góc né Boss không đánh, Khiên + Đậu thần.
5. **Mode 2 — Gom Quân Đấm Boss:** Chọn **Combo 27 Skill theo 3 hành tinh (Trái Đất / Namek / Xayda)**, tùy chọn **Nhường Last-Hit `<= X% HP`** + nút **Đấm Dứt Điểm**, tự nhặt đồ rơi 4s.
6. **Mode 3 — Chỉ Dò & Báo Radar Live:** Bám máu Boss + sĩ số khu + Telegram + nút Kẹp/Đấm 1 chạm.
7. **4 lớp chống vòng lặp vô tận:** Hủy dò mù bằng kill-feed `cmd=93`, giới hạn vòng quét + TTL, giữ khu nối pha (`phase_grace_sec`), phát hiện acc thiếu nhiệm vụ hành tinh (`map_unreachable`).

## Tải & Sử dụng
Tải gói đóng gói sẵn tại [Releases](https://github.com/Vhju0404/modx-autosanboss/releases) hoặc tại cổng [antibug.online](https://antibug.online), giải nén ra thư mục riêng và mở `ModX_HTeam_AutoSanBoss.exe`. Xem hướng dẫn chi tiết trong `HDSD.txt`.
