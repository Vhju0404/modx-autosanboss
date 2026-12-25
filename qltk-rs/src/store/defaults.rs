use std::collections::{HashMap, HashSet};
use crate::model::{AppSettings, ServerConfig};

pub fn default_official_servers() -> Vec<ServerConfig> {
    let rows = [
        ("sv1", "Vũ trụ 1", "dragon1.teamobi.com", 14445),
        ("sv2", "Vũ trụ 2", "dragon2.teamobi.com", 14445),
        ("sv3", "Vũ trụ 3", "dragon3.teamobi.com", 14445),
        ("sv4", "Vũ trụ 4", "dragon4.teamobi.com", 14445),
        ("sv5", "Vũ trụ 5", "dragon5.teamobi.com", 14445),
        ("sv6", "Vũ trụ 6", "dragon6.teamobi.com", 14445),
        ("sv7", "Vũ trụ 7", "dragon7.teamobi.com", 14445),
        ("sv8", "Vũ trụ 8", "dragon10.teamobi.com", 14446),
        ("sv9", "Vũ trụ 9", "dragon10.teamobi.com", 14447),
        ("sv10", "Vũ trụ 10", "dragon10.teamobi.com", 14445),
        ("sv11", "Vũ trụ 11", "dragon11.teamobi.com", 14445),
        ("sv12", "Vũ trụ 12", "dragon12.teamobi.com", 14445),
        ("sv13", "Vũ trụ 13", "dragon13.teamobi.com", 14446),
        ("sv14", "Vũ trụ 14", "dragon14.teamobi.com", 18001),
        ("sv15", "Vũ trụ 15", "dragon15.teamobi.com", 14445),
        ("super1", "Super 1", "dragon11.teamobi.com", 14446),
        ("super2", "Super 2", "dragonsuper.teamobi.com", 17001),
        ("super3", "Super 3", "dragonsuper3.teamobi.com", 17001),
        ("vip2", "VIP 2", "dragon11.teamobi.com", 18001),
        ("u1", "Universe 1", "dragon.indonaga.com", 14445),
        ("naga", "Naga", "dragon.indonaga.com", 14446),
    ];
    rows.iter()
        .map(|&(id, name, host, port)| ServerConfig {
            id: id.into(),
            name: name.into(),
            host: host.into(),
            port,
        })
        .collect()
}

pub fn sync_official_servers(servers: &mut Vec<ServerConfig>) -> bool {
    let official = default_official_servers();
    let by_id: HashMap<&str, &ServerConfig> = official.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut dirty = false;
    let mut existing = HashSet::new();
    for s in servers.iter_mut() {
        existing.insert(s.id.clone());
        if let Some(off) = by_id.get(s.id.as_str()) {
            if s.host.trim().is_empty() || s.port == 0 {
                s.host = off.host.clone();
                s.port = off.port;
                dirty = true;
            }
        }
    }
    for off in official {
        if !existing.contains(&off.id) {
            servers.push(off);
            dirty = true;
        }
    }
    dirty
}

pub fn default_settings() -> AppSettings {
    let mut s = AppSettings::default();
    s.normalize();
    s
}
