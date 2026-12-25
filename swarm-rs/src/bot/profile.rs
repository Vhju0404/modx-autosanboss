use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BossDirective {
    /// Stand at wait map (or stay put if `wait_map_id < 0`), listening to raw `cmd=93` with 0 zone spam.
    IdleWait {
        #[serde(default = "neg_one_i32")]
        wait_map_id: i32,
    },
    /// Pre-Camp a user-chosen map in a strictly distinct zone (`zone_id`, avoiding teammates in `avoid_zones`).
    /// Emits `CampBossSpotted` at 0ms the instant any matching Boss appears in sight (no `cmd=93` required!).
    CampZone {
        map_id: u16,
        zone_id: i8,
        #[serde(default)]
        avoid_zones: Vec<i8>,
        #[serde(default)]
        target_names: Vec<String>,
        #[serde(default = "bool_true")]
        keep_safe_corner: bool,
        #[serde(default = "bool_true")]
        use_shield: bool,
        #[serde(default = "bool_true")]
        eat_bean: bool,
    },
    /// Sweep assigned zones in `map_id`, reporting `found` / `empty` / `full` per zone.
    SweepZones {
        hunt_id: String,
        map_id: u16,
        #[serde(default)]
        zones: Vec<i8>,
        #[serde(default)]
        target_names: Vec<String>,
        #[serde(default)]
        group_id: String,
    },
    /// Lock `(map_id, zone_id)` anti-agro: stay in safe corner, NEVER attack Boss, report VIP & Boss status.
    LockZone {
        camp_id: String,
        map_id: u16,
        zone_id: i8,
        #[serde(default)]
        target_names: Vec<String>,
        #[serde(default = "bool_true")]
        keep_safe_corner: bool,
        #[serde(default = "bool_true")]
        use_shield: bool,
        #[serde(default = "bool_true")]
        eat_bean: bool,
    },
    /// Wait on same `map_id` in an adjacent zone (`!= avoid_zone_id`), ready to jump `cmd=21` into slot in <1s!
    StandbyReserve {
        camp_id: String,
        map_id: u16,
        avoid_zone_id: i8,
    },
    /// Temporarily jump out of `avoid_zone_id` to free 1 slot for VIP.
    YieldSlot {
        camp_id: String,
        map_id: u16,
        avoid_zone_id: i8,
        until_ms: i64,
    },
    /// Group-fight Boss in `(map_id, zone_id)` with optional `stop_hp_pct` Last-Hit yield for VIP + auto-loot.
    FightBoss {
        camp_id: String,
        map_id: u16,
        zone_id: i8,
        #[serde(default)]
        target_names: Vec<String>,
        #[serde(default)]
        stop_hp_pct: i32,
        #[serde(default = "bool_true")]
        auto_loot: bool,
        #[serde(default = "bool_true")]
        use_buffs: bool,
    },
}

impl Default for BossDirective {
    fn default() -> Self {
        BossDirective::IdleWait { wait_map_id: -1 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BossBotProfile {
    #[serde(default = "default_role")]
    pub role: String, // "worker" | "vip" | "scout"
    #[serde(default = "neg_one_i32")]
    pub wait_map_id: i32,
    #[serde(default)]
    pub vip_names: Vec<String>,
    #[serde(default)]
    pub attack_skill_ids: Vec<i8>,
    #[serde(default = "bool_true")]
    pub use_shield: bool,
    #[serde(default = "bool_true")]
    pub use_buffs: bool,
    #[serde(default = "bool_true")]
    pub eat_bean: bool,
    #[serde(default = "default_bean_hp")]
    pub eat_bean_hp_pct: i32,
    #[serde(default = "default_bean_mp")]
    pub eat_bean_mp_pct: i32,
    #[serde(default = "bool_true")]
    pub auto_loot_boss: bool,
    #[serde(default)]
    pub stop_hp_pct: i32,
    #[serde(default = "default_eco")]
    pub eco_mode: String,
    #[serde(default = "bool_true")]
    pub use_capsule: bool,
}

impl Default for BossBotProfile {
    fn default() -> Self {
        Self {
            role: "worker".into(),
            wait_map_id: -1,
            vip_names: Vec::new(),
            attack_skill_ids: Vec::new(),
            use_shield: true,
            use_buffs: true,
            eat_bean: true,
            eat_bean_hp_pct: 45,
            eat_bean_mp_pct: 20,
            auto_loot_boss: true,
            stop_hp_pct: 0,
            eco_mode: "grid".into(),
            use_capsule: true,
        }
    }
}

fn default_role() -> String { "worker".into() }
fn default_eco() -> String { "grid".into() }
fn default_bean_hp() -> i32 { 45 }
fn default_bean_mp() -> i32 { 20 }
fn neg_one_i32() -> i32 { -1 }
fn bool_true() -> bool { true }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BossSighting {
    pub char_id: i32,
    pub name: String,
    pub hp: i64,
    pub max_hp: i64,
    pub x: i16,
    pub y: i16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "ev_kind", rename_all = "snake_case")]
pub enum BossOutboundEvent {
    BossNotify {
        raw_msg: String,
        kind: String, // "spawn" | "kill"
        boss_name: String,
        map_name: String,
        map_id: i32,
        zone_hint: i8,
        killer: String,
    },
    ZoneScanResult {
        hunt_id: String,
        map_id: u16,
        zone_id: i8,
        status: String, // "found" | "empty" | "full"
        bosses: Vec<BossSighting>,
        num_players: i8,
        max_players: i8,
    },
    BossStatus {
        camp_id: String,
        map_id: u16,
        zone_id: i8,
        bosses: Vec<BossSighting>,
        num_players: i8,
        max_players: i8,
        vip_present: Vec<String>,
        others_count: i32,
    },
    BossCleared {
        camp_id: String,
        map_id: u16,
        zone_id: i8,
    },
    CampBossSpotted {
        map_id: u16,
        zone_id: i8,
        bosses: Vec<BossSighting>,
        num_players: i8,
        max_players: i8,
    },
    MapUnreachable {
        map_id: u16,
        required_task_id: i16,
        current_task_id: i16,
    },
    Log {
        level: String,
        message: String,
    },
}
