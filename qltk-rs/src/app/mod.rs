pub mod api;
pub mod http_server;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nro_swarm::bot::boss_catalog::BOSS_PRESETS;

use crate::manager::Manager;
use crate::model::{now_unix_ms, BootstrapPayload, LiveSnapshot};
use crate::store::layout::APP_VERSION;
use crate::store::Store;

pub struct App {
    pub base_dir: PathBuf,
    pub store: Arc<Store>,
    pub mgr: Arc<Manager>,
    pub active_ui_port: Mutex<i32>,
}

impl App {
    pub fn new(base_dir: PathBuf) -> Result<Arc<Self>, String> {
        let store = Arc::new(Store::open(&base_dir)?);
        let mgr = Manager::new(base_dir.clone(), store.clone());
        Ok(Arc::new(Self {
            base_dir,
            store,
            mgr,
            active_ui_port: Mutex::new(20369),
        }))
    }

    pub async fn startup(self: &Arc<Self>) -> Result<(), String> {
        let hub_port = self.mgr.start_services().await?;
        self.mgr.add_log(
            "INFO",
            "SYSTEM",
            &format!("MOD X Auto Săn Boss & Kẹp Khu Pro v{} khởi động (Hub TCP :{})", APP_VERSION, hub_port),
        );
        Ok(())
    }

    pub async fn shutdown(self: &Arc<Self>) {
        self.mgr.stop_all().await;
    }

    pub fn get_bootstrap(&self) -> BootstrapPayload {
        let (rows, fleet) = self.mgr.build_rows_and_fleet();
        BootstrapPayload {
            version: APP_VERSION.to_string(),
            ui_port: *self.active_ui_port.lock().unwrap(),
            hub_port: self.mgr.hub_port() as i32,
            settings: self.store.get_settings(),
            servers: self.store.get_servers(),
            presets: BOSS_PRESETS,
            proxies: self.store.get_proxies(),
            rows,
            fleet,
            logs: self.mgr.get_logs(),
        }
    }

    pub fn get_live_snapshot(&self) -> LiveSnapshot {
        let (rows, fleet) = self.mgr.build_rows_and_fleet();
        LiveSnapshot {
            ts_ms: now_unix_ms(),
            rows,
            fleet,
            logs: self.mgr.get_logs(),
            ui_port: *self.active_ui_port.lock().unwrap(),
            hub_port: self.mgr.hub_port() as i32,
            version: APP_VERSION.to_string(),
        }
    }
}
