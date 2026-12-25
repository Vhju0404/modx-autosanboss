//! Unified Master 0ms two-way `Hiện ⇄ Ẩn` relay viewer state (`nro-swarm` + `nro-client --relay`).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

#[derive(Default)]
pub struct RelayViewerState {
    want_viewer: Mutex<HashSet<String>>,
    relay_ports: Mutex<HashMap<String, u16>>,
}

impl RelayViewerState {
    pub fn set_want(&self, account_id: &str, want: bool) {
        let mut g = self.want_viewer.lock().unwrap();
        if want {
            g.insert(account_id.to_string());
        } else {
            g.remove(account_id);
        }
    }

    pub fn wants_viewer(&self, account_id: &str) -> bool {
        self.want_viewer.lock().unwrap().contains(account_id)
    }

    pub fn set_relay_port(&self, account_id: &str, port: u16) {
        let mut g = self.relay_ports.lock().unwrap();
        if port == 0 {
            g.remove(account_id);
        } else {
            g.insert(account_id.to_string(), port);
        }
    }

    pub fn get_relay_port(&self, account_id: &str) -> Option<u16> {
        self.relay_ports.lock().unwrap().get(account_id).copied()
    }

    pub fn clear_account(&self, account_id: &str) {
        self.want_viewer.lock().unwrap().remove(account_id);
        self.relay_ports.lock().unwrap().remove(account_id);
    }

    pub fn clear_all(&self) {
        self.want_viewer.lock().unwrap().clear();
        self.relay_ports.lock().unwrap().clear();
    }
}
