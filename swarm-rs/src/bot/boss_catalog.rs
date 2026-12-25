//! SSOT Boss Catalog, raw `cmd=93` parser, duplicate-map disambiguator, and hostile-boss predicate.
//! Shared between `nro-swarm` and `modx-qltk` so both layers agree 1-to-1 on every Boss name & Map ID.

use serde::{Deserialize, Serialize};

use crate::state::OtherCharState;
use crate::text::fold_vi;

/// Canonical NRO map names indexed by `map_id` (0..=164), matching TeaMobi `TileMap.mapNames`.
pub const NRO_MAP_NAMES: &[&str] = &[
    "Làng Aru", "Đồi hoa cúc", "Thung lũng tre", "Rừng nấm", "Rừng xương",
    "Đảo Kamê", "Đông Karin", "Làng Mori", "Đồi nấm tím", "Thị trấn Moori",
    "Thung lũng Namếc", "Thung lũng Maima", "Vực maima", "Đảo Guru", "Làng Kakarot",
    "Đồi hoang", "Làng Plant", "Rừng nguyên sinh", "Rừng thông Xayda", "Thành phố Vegeta",
    "Vách núi đen", "Nhà Gôhan", "Nhà Moori", "Nhà Broly", "Trạm tàu vũ trụ",
    "Trạm tàu vũ trụ", "Trạm tàu vũ trụ", "Rừng Bamboo", "Rừng dương xỉ", "Nam Kamê",
    "Đảo Bulông", "Núi hoa vàng", "Núi hoa tím", "Nam Guru", "Đông Nam Guru",
    "Rừng cọ", "Rừng đá", "Thung lũng đen", "Bờ vực đen", "Vách núi Aru",
    "Vách núi Moori", "Vực Plant", "Vách núi Aru", "Vách núi Moori", "Vách núi Kakarot",
    "Thần điện", "Tháp Karin", "Rừng Karin", "Hành tinh Kaio", "Phòng tập thời gian",
    "Thánh địa Kaio", "Đấu trường", "Đại hội võ thuật", "Tường thành 1", "Tầng 3",
    "Tầng 1", "Tầng 2", "Tầng 4", "Tường thành 2", "Tường thành 3",
    "Trại độc nhãn 1", "Trại độc nhãn 2", "Trại độc nhãn 3", "Trại lính Fide", "Núi dây leo",
    "Núi cây quỷ", "Trại quỷ già", "Vực chết", "Thung lũng Nappa", "Vực cấm",
    "Núi Appule", "Căn cứ Raspberry", "Thung lũng Raspberry", "Thung lũng chết", "Đồi cây Fide",
    "Khe núi tử thần", "Núi đá", "Rừng đá", "Lãnh địa Fize", "Núi khỉ đỏ",
    "Núi khỉ vàng", "Hang quỷ chim", "Núi khỉ đen", "Hang khỉ đen", "Siêu Thị",
    "Hành tinh M-2", "Hành tinh Polaris", "Hành tinh Cretaceous", "Hành tinh Monmaasu", "Hành tinh Rudeeze",
    "Hành tinh Gelbo", "Hành tinh Tigere", "Thành phố phía đông", "Thành phố phía nam", "Đảo Balê",
    "Map 95", "Cao nguyên", "Thành phố phía bắc", "Ngọn núi phía bắc", "Thung lũng phía bắc",
    "Thị trấn Ginder", "Map 101", "Nhà Bunma", "Võ đài Xên bọ hung", "Sân sau siêu thị",
    "Cánh đồng tuyết", "Rừng tuyết", "Núi tuyết", "Dòng sông băng", "Rừng băng",
    "Hang băng", "Đông Nam Karin", "Võ đài Hạt Mít", "Đại hội võ thuật", "Cổng phi thuyền",
    "Phòng chờ", "Thánh địa Kaio", "Cửa Ải 1", "Cửa Ải 2", "Cửa Ải 3",
    "Phòng chỉ huy", "Đấu trường", "Ngũ Hành Sơn 1", "Ngũ Hành Sơn 2", "Ngũ Hành Sơn 3",
    "Võ đài Bang", "Thành phố Santa", "Cổng phi thuyền", "Bụng Mabư", "Đại hội võ thuật",
    "Đại hội võ thuật Vũ Trụ", "Hành Tinh Yardart", "Hành Tinh Yardart 2", "Hành Tinh Yardart 3", "ĐHVT Vũ Trụ 6-7",
    "Động hải tặc", "Hang Bạch Tuộc", "Động kho báu", "Cảng hải tặc", "Hành tinh Potaufeu",
    "Hang động Potaufeu", "Con đường rắn độc 1", "Con đường rắn độc 2", "Con đường rắn độc 3", "Hoang mạc",
    "Võ Đài Siêu Cấp", "Tây Karin", "Sa mạc", "Lâu đài Lychee", "Thành phố Santa",
    "Lôi Đài", "Hành tinh bóng tối", "Vùng đất băng giá", "Lãnh địa bang hội", "Hành tinh Bill",
    "Hành tinh ngục tù", "Tây thánh địa", "Đông thánh địa", "Bắc thánh địa", "Nam thánh địa",
    "Khu hang động", "Bìa rừng nguyên thủy", "Rừng nguyên thủy", "Làng Plant nguyên thủy", "Tranh ngọc Namếc",
];

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct BossPresetMeta {
    pub id: &'static str,
    pub label: &'static str,
    pub planet_hint: &'static str,
    pub name_patterns: &'static [&'static str],
    pub allowed_maps: &'static [u16],
    pub wait_map: u16,
    pub multi_phase: bool,
    pub has_notify: bool,
    pub min_task_id: i16,
}

/// Complete ground-truth boss groups. Notice `tdst_fide` (`{79, 82, 83}`) and `tdst_namec`
/// (`{10, 11, 12, 25, 31, 32, 33, 34, 43}`) have disjoint `allowed_maps` despite sharing 5 boss names!
pub const BOSS_PRESETS: &[BossPresetMeta] = &[
    BossPresetMeta {
        id: "tdst_fide",
        label: "Tiểu Đội Sát Thủ (Fide / Nappa)",
        planet_hint: "Nappa / Khỉ (M79, M82, M83)",
        name_patterns: &["so 4", "so 3", "so 2", "so 1", "tieu doi truong"],
        allowed_maps: &[82, 83, 79],
        wait_map: 79,
        multi_phase: true,
        has_notify: true,
        min_task_id: 22,
    },
    BossPresetMeta {
        id: "tdst_namec",
        label: "Tiểu Đội Sát Thủ (Namếc · Hồng Ngọc)",
        planet_hint: "Hành tinh Namếc (M10..12, M25, M31..34, M43)",
        name_patterns: &["so 4", "so 3", "so 2", "so 1", "tieu doi truong"],
        allowed_maps: &[43, 11, 12, 10, 31, 32, 33, 34, 25],
        wait_map: 11,
        multi_phase: true,
        has_notify: true,
        min_task_id: 0,
    },
    BossPresetMeta {
        id: "fide",
        label: "Fide Đại Ca (1 - 2 - 3)",
        planet_hint: "Núi khỉ vàng (M80)",
        name_patterns: &["fide dai ca"],
        allowed_maps: &[80],
        wait_map: 80,
        multi_phase: true,
        has_notify: true,
        min_task_id: 22,
    },
    BossPresetMeta {
        id: "kuku_rambo",
        label: "Kuku · Mập Đầu Đinh · Rambo",
        planet_hint: "Nappa (M63..77)",
        name_patterns: &["kuku", "map dau dinh", "rambo"],
        allowed_maps: &[68, 69, 70, 71, 72, 64, 65, 63, 66, 67, 73, 74, 75, 76, 77],
        wait_map: 68,
        multi_phase: false,
        has_notify: false,
        min_task_id: 22,
    },
    BossPresetMeta {
        id: "android_19_20",
        label: "Android 19 · Dr.Kôrê (Tương Lai)",
        planet_hint: "Tương Lai (M93, M94, M96)",
        name_patterns: &["android 19", "android 20", "dr.kore", "dr kore", "kore"],
        allowed_maps: &[93, 94, 96],
        wait_map: 94,
        multi_phase: true,
        has_notify: true,
        min_task_id: 25,
    },
    BossPresetMeta {
        id: "pic_poc_kk",
        label: "Pic · Poc · King Kong (Tương Lai)",
        planet_hint: "Tương Lai (M97, M98, M99)",
        name_patterns: &["pic", "poc", "king kong"],
        allowed_maps: &[97, 98, 99],
        wait_map: 98,
        multi_phase: true,
        has_notify: true,
        min_task_id: 25,
    },
    BossPresetMeta {
        id: "android_13_15",
        label: "Android 13 · 14 · 15 (Sân sau siêu thị)",
        planet_hint: "Sân sau siêu thị (M104)",
        name_patterns: &["android 13", "android 14", "android 15"],
        allowed_maps: &[104],
        wait_map: 104,
        multi_phase: true,
        has_notify: true,
        min_task_id: 0,
    },
    BossPresetMeta {
        id: "xen",
        label: "Xên Bọ Hung · Xên Hoàn Thiện · Siêu Bọ Hung",
        planet_hint: "Tương Lai (M100, M103)",
        name_patterns: &["xen bo hung", "xen hoan thien", "sieu bo hung", "xen con"],
        allowed_maps: &[100, 103],
        wait_map: 100,
        multi_phase: true,
        has_notify: true,
        min_task_id: 25,
    },
    BossPresetMeta {
        id: "black_goku",
        label: "Black Goku · Super Black Goku (Tương Lai)",
        planet_hint: "Tương Lai (M92..100, M102..103)",
        name_patterns: &["black goku", "zamasu"],
        allowed_maps: &[92, 93, 94, 96, 97, 98, 99, 100, 102, 103],
        wait_map: 92,
        multi_phase: true,
        has_notify: true,
        min_task_id: 25,
    },
    BossPresetMeta {
        id: "cooler",
        label: "Cooler · Cooler 2 (Cold)",
        planet_hint: "Hành tinh Cold (M105..110)",
        name_patterns: &["cooler"],
        allowed_maps: &[105, 106, 107, 108, 109, 110],
        wait_map: 109,
        multi_phase: true,
        has_notify: true,
        min_task_id: 31,
    },
    BossPresetMeta {
        id: "broly",
        label: "Super Broly (Mọi map)",
        planet_hint: "Toàn vũ trụ",
        name_patterns: &["super broly", "broly"],
        allowed_maps: &[],
        wait_map: 5,
        multi_phase: false,
        has_notify: true,
        min_task_id: 0,
    },
];

pub fn find_preset(id: &str) -> Option<&'static BossPresetMeta> {
    BOSS_PRESETS.iter().find(|p| p.id == id)
}

pub fn map_name_static(map_id: u16) -> &'static str {
    NRO_MAP_NAMES.get(map_id as usize).copied().unwrap_or("Map")
}

/// Minimum `task_id` required to enter `map_id` via standard Xmap gates.
pub fn required_task_for_map(map_id: u16) -> i16 {
    match map_id {
        63..=83 => 22,       // Nappa / Fide
        92..=103 => 25,      // Tương Lai (Calick)
        105..=110 => 31,     // Cold
        _ => 0,
    }
}

/// Normalize string to ASCII lowercase words separated by single spaces (preserving word boundaries so
/// `"so 4"` matches `"Số 4"` cleanly without false-matching `"Số 40"`).
pub fn norm_words(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        let mapped = match ch {
            'á' | 'à' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ấ' | 'ầ' | 'ẩ' | 'ẫ' | 'ậ'
            | 'Á' | 'À' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ắ' | 'Ằ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'Â' | 'Ấ' | 'Ầ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
            'é' | 'è' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ'
            | 'É' | 'È' | 'Ẻ' | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ế' | 'Ề' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
            'í' | 'ì' | 'ỉ' | 'ĩ' | 'ị' | 'Í' | 'Ì' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
            'ó' | 'ò' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ'
            | 'Ó' | 'Ò' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ố' | 'Ồ' | 'Ổ' | 'Ỗ' | 'Ộ' | 'Ơ' | 'Ớ' | 'Ờ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
            'ú' | 'ù' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự'
            | 'Ú' | 'Ù' | 'Ủ' | 'Ũ' | 'Ụ' | 'Ư' | 'Ứ' | 'Ừ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
            'ý' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ý' | 'Ỳ' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
            'đ' | 'Đ' => 'd',
            c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase(),
            _ => ' ',
        };
        if mapped == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

/// Whole-word / phrase match (`"so 4"` matches `"Số 4"` or `"Số 4 (Fide)"`, never `"Số 40"`).
pub fn boss_name_matches(actual: &str, pattern: &str) -> bool {
    let a = norm_words(actual);
    let p = norm_words(pattern);
    if a.is_empty() || p.is_empty() {
        return false;
    }
    let hay = format!(" {} ", a);
    let needle = format!(" {} ", p);
    hay.contains(&needle)
}

pub fn boss_name_matches_any(actual: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return true;
    }
    patterns.iter().any(|p| boss_name_matches(actual, p))
}

/// SSOT filter excluding benign `type_pk == 5` event NPCs (Ăn trộm, Xinbato, Ở dơ, Trọng tài, Noel, etc.).
pub fn is_benign_type_pk5(name: &str, max_hp: i64) -> bool {
    if max_hp > 0 && max_hp <= 5_000 {
        return true;
    }
    let f = fold_vi(name);
    if f.contains("antrom")
        || f.contains("xinbato")
        || f.contains("trongtai")
        || f.contains("onggianoel")
        || f.contains("lancon")
        || f.contains("thongoc")
        || f.contains("nguoituyet")
    {
        return true;
    }
    matches_exact_or_numbered(&f, "odo") || matches_exact_or_numbered(&f, "bima")
}

fn matches_exact_or_numbered(compact: &str, prefix: &str) -> bool {
    if let Some(rest) = compact.strip_prefix(prefix) {
        rest.is_empty() || rest.as_bytes()[0].is_ascii_digit()
    } else {
        false
    }
}

/// SSOT: true iff `c` is a real living hostile Boss (`type_pk == 5`, alive, not benign NPC, not pet/self).
pub fn is_hostile_boss_char(c: &OtherCharState, my_char_id: i32) -> bool {
    if c.is_die || c.hp <= 0 || c.type_pk != 5 {
        return false;
    }
    if c.char_id == my_char_id || c.char_id == -my_char_id {
        return false;
    }
    if c.name.starts_with('$') || c.name.starts_with('#') {
        return false;
    }
    !is_benign_type_pk5(&c.name, c.max_hp)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ParsedBossNotify {
    Spawn {
        boss_name: String,
        map_name: String,
        map_id: i32,
        zone_hint: i8,
    },
    Kill {
        killer: String,
        boss_name: String,
    },
}

/// Resolve a TeaMobi `cmd=93` map name string to canonical `map_id` with both duplicate-name traps locked:
/// 1. `"Trạm tàu vũ trụ"` (`24`/`25`/`26`) + TDST (`Số 1..4` / `Tiểu Đội Trưởng`) => **`25` (Namếc)**!
/// 2. `"Vách núi Moori"` (`40`/`43`) & starter cliffs (`39`/`40`/`155`) => skip `39, 40, 155` so **`43`** wins!
pub fn resolve_boss_map_id(boss_name: &str, map_name: &str, dynamic_names: &[String]) -> i32 {
    let want = norm_words(map_name);
    if want.is_empty() {
        return -1;
    }
    let bn = norm_words(boss_name);
    let is_tdst = bn.starts_with("tieu doi truong") || bn.starts_with("so ");
    if is_tdst && want == "tram tau vu tru" {
        return 25;
    }
    let is_nappa_rock_boss = matches!(bn.as_str(), "kuku" | "map dau dinh" | "rambo");
    if is_nappa_rock_boss && want == "rung da" {
        return 77;
    }

    let lookup = |idx: usize| -> Option<&str> {
        if let Some(s) = dynamic_names.get(idx) {
            if !s.trim().is_empty() {
                return Some(s.as_str());
            }
        }
        NRO_MAP_NAMES.get(idx).copied()
    };
    let len = dynamic_names.len().max(NRO_MAP_NAMES.len());

    // Pass 1: exact normalized match (skip 39, 40, 155 matching verified NRO mod behavior).
    for i in 0..len {
        if matches!(i, 39 | 40 | 155) {
            continue;
        }
        if let Some(name) = lookup(i) {
            if norm_words(name) == want {
                return i as i32;
            }
        }
    }
    // Pass 2: longest substring match fallback.
    let mut best_id = -1i32;
    let mut best_len = 0usize;
    for i in 0..len {
        if matches!(i, 39 | 40 | 155) {
            continue;
        }
        if let Some(name) = lookup(i) {
            let n = norm_words(name);
            if n.len() >= 3 && n.len() > best_len && want.contains(&n) {
                best_id = i as i32;
                best_len = n.len();
            }
        }
    }
    best_id
}

fn strip_color_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'|' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < bytes.len() && bytes[j] == b'|' {
                i = j + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Parse raw `cmd=93` server broadcast into `Spawn` or `Kill`.
pub fn parse_boss_notify(raw: &str, dynamic_map_names: &[String]) -> Option<ParsedBossNotify> {
    let cleaned = strip_color_codes(raw)
        .replace(['\r', '\n'], " ");
    let t = cleaned.trim().trim_start_matches('!').trim();
    if t.is_empty() {
        return None;
    }
    let low = t.to_lowercase();

    // 1. Kill-feed: "<Killer>: Đã tiêu diệt được <Boss> mọi người đều ngưỡng mộ."
    for key in ["đã tiêu diệt được ", "tiêu diệt được ", "đã tiêu diệt "] {
        if let Some(pos) = low.find(key) {
            let killer = t[..pos]
                .trim()
                .trim_end_matches([':', '：', '-', ' '])
                .trim()
                .to_string();
            let rest = &t[pos + key.len()..];
            let rest_low = rest.to_lowercase();
            let end = rest_low
                .find(" mọi")
                .or_else(|| rest.find('.'))
                .unwrap_or(rest.len());
            let boss_name = rest[..end].trim().trim_end_matches(['.', '!', ' ']).to_string();
            if !boss_name.is_empty() {
                return Some(ParsedBossNotify::Kill { killer, boss_name });
            }
        }
    }

    // 2. Spawn: "BOSS <Name> vừa xuất hiện tại <Map>[ khu <Z>]"
    if !low.starts_with("boss") {
        return None;
    }
    let spawn_keys = [
        " vừa xuất hiện tại ",
        " xuất hiện tại ",
        " vừa xuất hiện ở ",
        " xuất hiện ở ",
        " has appeared at ",
        " appeared at ",
        " appear at ",
    ];
    let mut found_at = None;
    for k in spawn_keys {
        if let Some(idx) = low.find(k) {
            found_at = Some((idx, k.len()));
            break;
        }
    }
    let (at, klen) = found_at?;
    let boss_name = t[4..at]
        .trim()
        .trim_start_matches([':', '：', '-', ' '])
        .trim()
        .to_string();
    let mut map_part = t[at + klen..].trim().to_string();
    let mut zone_hint: i8 = -1;
    let map_low = map_part.to_lowercase();
    if let Some(kpos) = map_low.rfind(" khu") {
        let tail = map_part[kpos + 4..]
            .replace("vực", " ")
            .replace("VỰC", " ");
        let digits: String = tail.chars().filter(|c| c.is_ascii_digit()).collect();
        let non_junk = tail
            .chars()
            .filter(|c| !c.is_ascii_digit() && !matches!(c, '.' | '!' | ',' | ';' | ':' | ' '))
            .count();
        if !digits.is_empty() && non_junk == 0 {
            if let Ok(z) = digits.parse::<i8>() {
                zone_hint = z;
                map_part = map_part[..kpos].trim().to_string();
            }
        }
    }
    map_part = map_part.trim_end_matches(['.', '!', ',', ';', ':', ' ']).trim().to_string();
    if boss_name.is_empty() || map_part.is_empty() {
        return None;
    }
    let map_id = resolve_boss_map_id(&boss_name, &map_part, dynamic_map_names);
    Some(ParsedBossNotify::Spawn {
        boss_name,
        map_name: map_part,
        map_id,
        zone_hint,
    })
}
