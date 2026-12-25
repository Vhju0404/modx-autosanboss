//! JSON-RPC API router for `ModX_HTeam_AutoSanBoss` Web QLTK.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::account_parser::parse_account_line;
use crate::app::App;
use crate::captcha;
use crate::manager::boss_coord::make_custom_rule_template;
use crate::model::{now_unix_ms, Account, AppSettings};
use crate::proxy;
use crate::store::gen_id;

impl App {
    pub async fn dispatch_api(self: &Arc<Self>, method: &str, args: Vec<Value>) -> Result<Value, String> {
        match method {
            "GetBootstrap" => serde_json::to_value(self.get_bootstrap()).map_err(|e| e.to_string()),
            "GetLiveSnapshot" => serde_json::to_value(self.get_live_snapshot()).map_err(|e| e.to_string()),

            // Accounts
            "UpsertAccount" => {
                let acc: Account = arg(&args, 0)?;
                let saved = self.store.upsert_account(acc)?;
                self.mgr.emit_sse_pulse();
                serde_json::to_value(saved).map_err(|e| e.to_string())
            }
            "ImportAccounts" => {
                let text: String = arg(&args, 0)?;
                let def_srv: String = arg_opt(&args, 1).unwrap_or_else(|| "sv1".into());
                let def_role: String = arg_opt(&args, 2).unwrap_or_else(|| "worker".into());
                let servers = self.store.get_servers();
                let mut added = 0usize;
                let mut skipped = 0usize;
                for line in text.lines() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Some(row) = parse_account_line(line, &def_srv, &servers) {
                        let acc = Account {
                            id: gen_id("acc"),
                            username: row.username,
                            password: row.password,
                            server_id: row.server_id,
                            role: def_role.clone(),
                            proxy_id: String::new(),
                            enabled: true,
                            note: String::new(),
                        };
                        if self.store.upsert_account(acc).is_ok() {
                            added += 1;
                        } else {
                            skipped += 1;
                        }
                    } else {
                        skipped += 1;
                    }
                }
                self.mgr.add_log("INFO", "QLTK", &format!("Đã nhập {} tài khoản (vai trò: {})", added, def_role));
                self.mgr.emit_sse_pulse();
                Ok(json!({ "added": added, "skipped": skipped }))
            }
            "DeleteAccounts" => {
                let ids: Vec<String> = arg(&args, 0)?;
                self.mgr.stop_accounts(&ids).await;
                let n = self.store.delete_accounts(&ids)?;
                self.mgr.emit_sse_pulse();
                Ok(json!({ "deleted": n }))
            }
            "SetAccountsRole" => {
                let ids: Vec<String> = arg(&args, 0)?;
                let role: String = arg(&args, 1)?;
                let n = self.store.set_accounts_role(&ids, &role)?;
                self.mgr.broadcast_config_sync();
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                Ok(json!({ "updated": n }))
            }
            "StartAccounts" => {
                let ids: Vec<String> = arg(&args, 0)?;
                let visible: bool = arg_opt(&args, 1).unwrap_or(false);
                let mgr = self.mgr.clone();
                tokio::spawn(async move {
                    mgr.start_accounts(&ids, visible).await;
                });
                Ok(json!({ "ok": true }))
            }
            "SwitchAccountMode" => {
                let id: String = arg(&args, 0)?;
                let visible: bool = arg(&args, 1)?;
                self.mgr.switch_account_mode(&id, visible).await;
                Ok(json!({ "ok": true }))
            }
            "StopAccounts" => {
                let ids: Vec<String> = arg(&args, 0)?;
                self.mgr.stop_accounts(&ids).await;
                Ok(json!({ "ok": true }))
            }
            "StopAll" => {
                self.mgr.stop_all().await;
                Ok(json!({ "ok": true }))
            }
            "ArrangeWindows" => {
                self.mgr.viewers.arrange_all_sorted();
                Ok(json!({ "ok": true }))
            }

            // Boss Operations (Battlefield Controls)
            "StartManualCampaign" => {
                let server_id: String = arg(&args, 0)?;
                let map_id: u16 = arg(&args, 1)?;
                let zone_id: i8 = arg(&args, 2)?;
                let mode: String = arg_opt(&args, 3).unwrap_or_else(|| "lock".into());
                let label: String = arg_opt(&args, 4).unwrap_or_default();
                let target_names: Vec<String> = arg_opt(&args, 5).unwrap_or_default();
                let cfg = self.store.get_settings();
                let cid = self.mgr.coord.lock().unwrap().start_manual_campaign(
                    &server_id,
                    map_id,
                    zone_id,
                    &mode,
                    &label,
                    target_names,
                    cfg.stop_hp_pct,
                    now_unix_ms(),
                );
                self.mgr.add_log(
                    "BOSS",
                    &server_id.to_uppercase(),
                    &format!("🎯 Mở chiến dịch {} thủ công: M{} K{} ({})", mode, map_id, zone_id, cid),
                );
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                Ok(json!({ "camp_id": cid }))
            }
            "YieldOneSlot" => {
                let camp_id: String = arg(&args, 0)?;
                let secs: i64 = arg_opt(&args, 1).unwrap_or(15);
                let acc_id = self.mgr.coord.lock().unwrap().yield_one_slot(&camp_id, secs, now_unix_ms())?;
                self.mgr.add_log("BOSS", "KẸP KHU", &format!("🔓 Đã nhả 1 slot ({}s) cho Acc Chính vào ({})", secs, camp_id));
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                Ok(json!({ "yielded_account_id": acc_id }))
            }
            "SwitchCampaignMode" => {
                let camp_id: String = arg(&args, 0)?;
                let mode: String = arg(&args, 1)?;
                let finish_now: bool = arg_opt(&args, 2).unwrap_or(false);
                self.mgr.coord.lock().unwrap().switch_campaign_mode(&camp_id, &mode, finish_now)?;
                self.mgr.add_log(
                    "BOSS",
                    "CHIẾN DỊCH",
                    &format!("⚡ Đổi nóng {} → mode={} finish_now={}", camp_id, mode, finish_now),
                );
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                Ok(json!({ "ok": true }))
            }
            "StopCampaign" => {
                let camp_id: String = arg(&args, 0)?;
                let ok = self.mgr.coord.lock().unwrap().stop_campaign(&camp_id);
                if ok {
                    self.mgr.add_log("INFO", "CHIẾN DỊCH", &format!("⏹ Đã xả khu / dừng {}", camp_id));
                }
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                Ok(json!({ "stopped": ok }))
            }
            "StopHunt" => {
                let hunt_id: String = arg(&args, 0)?;
                let ok = self.mgr.coord.lock().unwrap().stop_hunt(&hunt_id);
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                Ok(json!({ "stopped": ok }))
            }

            // Settings & Custom Bosses
            "SaveSettings" => {
                let next: AppSettings = arg(&args, 0)?;
                let saved = self.store.save_settings(next)?;
                self.mgr.broadcast_config_sync();
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                serde_json::to_value(saved).map_err(|e| e.to_string())
            }
            "AddCustomBoss" => {
                let name: String = arg(&args, 0)?;
                let patterns: Vec<String> = arg(&args, 1)?;
                let map_ids: Vec<u16> = arg(&args, 2)?;
                let require_notify: bool = arg_opt(&args, 3).unwrap_or(true);
                let scan_interval_sec: u64 = arg_opt(&args, 4).unwrap_or(90);
                let multi_phase: bool = arg_opt(&args, 5).unwrap_or(false);
                let mut cfg = self.store.get_settings();
                let rule = make_custom_rule_template(&name, patterns, map_ids, require_notify, scan_interval_sec, multi_phase);
                cfg.custom_bosses.push(rule);
                let saved = self.store.save_settings(cfg)?;
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                serde_json::to_value(saved).map_err(|e| e.to_string())
            }
            "DeleteCustomBoss" => {
                let rule_id: String = arg(&args, 0)?;
                let mut cfg = self.store.get_settings();
                cfg.custom_bosses.retain(|r| r.id != rule_id);
                let saved = self.store.save_settings(cfg)?;
                self.mgr.reconcile_fleet();
                self.mgr.emit_sse_pulse();
                serde_json::to_value(saved).map_err(|e| e.to_string())
            }

            // Proxies
            "ImportProxies" => {
                let text: String = arg(&args, 0)?;
                let def_type: String = arg_opt(&args, 1).unwrap_or_else(|| "socks5".into());
                let mut list = self.store.get_proxies();
                let mut added = 0usize;
                for line in text.lines() {
                    if let Ok(mut item) = proxy::parse_line(line, &def_type) {
                        if item.id.is_empty() {
                            item.id = gen_id("px");
                        }
                        list.push(item);
                        added += 1;
                    }
                }
                self.store.save_proxies(list.clone())?;
                Ok(json!({ "added": added, "proxies": list }))
            }
            "DeleteProxies" => {
                let ids: Vec<String> = arg(&args, 0)?;
                let mut list = self.store.get_proxies();
                list.retain(|p| !ids.contains(&p.id));
                self.store.save_proxies(list.clone())?;
                Ok(json!({ "proxies": list }))
            }
            "TestProxies" => {
                let list = self.store.get_proxies();
                let tested = proxy::check_batch(list, "dragon1.teamobi.com".into(), 14445, 8).await;
                self.store.save_proxies(tested.clone())?;
                Ok(json!({ "proxies": tested }))
            }
            "TestRotatingProxy" => {
                let raw: String = arg(&args, 0)?;
                let ptype: String = arg_opt(&args, 1).unwrap_or_else(|| "socks5".into());
                let item = proxy::parse_line(&raw, &ptype)?;
                let tested = proxy::check_batch(vec![item], "dragon1.teamobi.com".into(), 14445, 1).await;
                let first = tested.into_iter().next().ok_or("test proxy thất bại")?;
                serde_json::to_value(first).map_err(|e| e.to_string())
            }

            // Captcha & Telegram & Logs
            "CheckCaptchaKey" => {
                let api_url: String = arg_opt(&args, 0).unwrap_or_default();
                let api_key: String = arg(&args, 1)?;
                let res = tokio::task::spawn_blocking(move || captcha::check_key(&api_url, &api_key))
                    .await
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }
            "TestTelegram" => {
                let token: String = arg(&args, 0)?;
                let chat_id: String = arg(&args, 1)?;
                let tg = self.mgr.telegram.clone();
                tokio::task::spawn_blocking(move || {
                    tg.send(
                        &token,
                        &chat_id,
                        "",
                        Duration::ZERO,
                        "✅ <b>MOD X · Auto Săn Boss & Kẹp Khu Pro</b> kết nối Telegram thành công!",
                    )
                })
                .await
                .map_err(|e| e.to_string())??;
                Ok(json!({ "ok": true }))
            }
            "ClearLogs" => {
                self.mgr.clear_logs();
                self.mgr.emit_sse_pulse();
                Ok(json!({ "ok": true }))
            }
            _ => Err(format!("unknown method: {}", method)),
        }
    }
}

fn arg<T: serde::de::DeserializeOwned>(args: &[Value], idx: usize) -> Result<T, String> {
    let v = args.get(idx).cloned().ok_or_else(|| format!("thiếu tham số #{}", idx))?;
    serde_json::from_value(v).map_err(|e| format!("tham số #{}: {}", idx, e))
}

fn arg_opt<T: serde::de::DeserializeOwned>(args: &[Value], idx: usize) -> Option<T> {
    let v = args.get(idx)?.clone();
    if v.is_null() {
        return None;
    }
    serde_json::from_value(v).ok()
}
