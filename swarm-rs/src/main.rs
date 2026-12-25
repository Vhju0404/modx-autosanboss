use std::path::PathBuf;
use std::sync::Arc;

use nro_swarm::daemon::run_daemon;
use nro_swarm::world::graph::MapGraph;
use nro_swarm::world::shared::SharedWorld;

fn resolve_assets_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join("assets").join("files");
            if cand.is_dir() {
                return cand;
            }
            let cand2 = dir.join("game").join("assets").join("files");
            if cand2.is_dir() {
                return cand2;
            }
        }
    }
    PathBuf::from("game").join("assets").join("files")
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut assets_dir: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--assets" && i + 1 < args.len() {
            assets_dir = Some(PathBuf::from(&args[i + 1]));
            i += 1;
        }
        i += 1;
    }
    let dir = assets_dir.unwrap_or_else(resolve_assets_dir);
    let world = SharedWorld::load(&dir);
    let graph = Arc::new(MapGraph::nro_default());
    run_daemon(world, graph).await;
}
