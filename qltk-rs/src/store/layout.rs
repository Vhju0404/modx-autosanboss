pub const APP_VERSION: &str = "1.0.1-test";

pub const APP_ICON_BYTES: &[u8] = include_bytes!("../../../build/appicon.ico");

pub fn tray_tooltip_text(port: i32) -> String {
    format!("MOD X · Auto Săn Boss & Kẹp Khu Pro v{} (:{})", APP_VERSION, port)
}

pub fn lookup_frontend_asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    let p = path.trim_start_matches('/');
    match p {
        "" | "index.html" => Some((
            "text/html; charset=utf-8",
            include_bytes!("../../../frontend/index.html"),
        )),
        "styles.css" => Some((
            "text/css; charset=utf-8",
            include_bytes!("../../../frontend/styles.css"),
        )),
        "js/maps.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../frontend/js/maps.js"),
        )),
        "js/app.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../frontend/js/app.js"),
        )),
        "js/tab_battle.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../frontend/js/tab_battle.js"),
        )),
        "js/tab_accounts.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../frontend/js/tab_accounts.js"),
        )),
        "js/tab_settings.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../frontend/js/tab_settings.js"),
        )),
        "js/tab_proxy_log.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../frontend/js/tab_proxy_log.js"),
        )),
        _ => None,
    }
}
