use crate::db;
use crate::state::AppState;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::mpsc;

pub async fn ws_handler(ws: WebSocketUpgrade, State(st): State<AppState>) -> Response {
    ws.on_upgrade(|socket| handle_socket(socket, st))
}

async fn handle_socket(socket: WebSocket, st: AppState) {
    let (mut sink, mut stream) = socket.split();

    // 首条消息必须是 hello（10s 内）
    let hello = match tokio::time::timeout(Duration::from_secs(10), stream.next()).await {
        Ok(Some(Ok(msg))) => msg,
        _ => return,
    };
    let Ok(text) = hello.to_text() else { return };
    let Ok(env) = serde_json::from_str::<Value>(text) else { return };
    if env["type"] != "hello" {
        return;
    }
    let device_id = env["deviceId"].as_str().unwrap_or("").to_string();
    let token = env["payload"]["token"].as_str().unwrap_or("");

    let authed = {
        let conn = st.db.lock().unwrap();
        let stored: Option<String> = conn
            .query_row(
                "SELECT token_hash FROM devices WHERE id = ?1",
                [&device_id],
                |r| r.get(0),
            )
            .ok();
        stored.map(|h| h == db::sha256_hex(token)).unwrap_or(false)
    };
    if !authed {
        let _ = sink
            .send(Message::text(
                json!({"type":"hello_reject","reason":"invalid credentials"}).to_string(),
            ))
            .await;
        return;
    }

    set_status(&st, &device_id, "online");
    insert_event(&st, &device_id, "online", json!({}), None);
    tracing::info!(device = %device_id, "device online");

    let (tx, mut rx) = mpsc::channel::<String>(32);
    st.cmd_senders.lock().unwrap().insert(device_id.clone(), tx);

    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sink.send(Message::text(msg)).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(_) => {
                let Ok(text) = msg.to_text() else { continue };
                let Ok(env) = serde_json::from_str::<Value>(text) else { continue };
                handle_message(&st, &device_id, &env);
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    writer.abort();
    st.cmd_senders.lock().unwrap().remove(&device_id);
    let screen_off: bool = {
        let conn = st.db.lock().unwrap();
        conn.query_row(
            "SELECT COALESCE(screen,0) FROM devices WHERE id=?1",
            [&device_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
            == 0
    };
    if screen_off {
        set_status(&st, &device_id, "idle");
    } else {
        set_status(&st, &device_id, "offline");
        insert_event(&st, &device_id, "offline", json!({"reason":"connection closed"}), None);
        tracing::info!(device = %device_id, "device offline");
    }
}

fn handle_message(st: &AppState, device_id: &str, env: &Value) {
    let now = db::now();
    match env["type"].as_str().unwrap_or("") {
        "heartbeat" => {
            let p = &env["payload"];
            let conn = st.db.lock().unwrap();
            let _ = conn.execute(
                "UPDATE devices SET last_seen_at=?1, battery=?2, screen=?3, network=?4,
                 android_ver=COALESCE(NULLIF(?5,''),android_ver),
                 brand=COALESCE(NULLIF(?6,''),brand),
                 model=COALESCE(NULLIF(?7,''),model),
                 agent_ver=COALESCE(NULLIF(?8,''),agent_ver)
                 WHERE id=?9",
                rusqlite::params![
                    now,
                    p["battery"].as_i64(),
                    p["screen"].as_bool().map(|b| b as i64),
                    p["network"].as_str(),
                    p["androidVer"].as_str().unwrap_or(""),
                    p["brand"].as_str().unwrap_or(""),
                    p["model"].as_str().unwrap_or(""),
                    p["agentVer"].as_str().unwrap_or(""),
                    device_id,
                ],
            );
            drop(conn);
            crate::rules::on_heartbeat(st, device_id);
        }
        "event" => {
            let p = &env["payload"];
            let etype = p["etype"].as_str().unwrap_or("unknown");
            let device_ts = p["deviceTs"].as_i64();
            insert_event(st, device_id, etype, p["data"].clone(), device_ts);
            if etype == "app_change" {
                if let Some(pkg) = p["data"]["package"].as_str() {
                    let conn = st.db.lock().unwrap();
                    let _ = conn.execute(
                        "UPDATE devices SET current_app=?1 WHERE id=?2",
                        rusqlite::params![pkg, device_id],
                    );
                }
            }
            crate::rules::on_event(st, device_id, etype, &p["data"]);
            if etype == "screen_off" {
                let conn = st.db.lock().unwrap();
                let _ = conn.execute(
                    "UPDATE devices SET status='idle', screen=0 WHERE id=?1",
                    [device_id],
                );
            } else if etype == "screen_on" {
                let conn = st.db.lock().unwrap();
                let _ = conn.execute(
                    "UPDATE devices SET status='online', screen=1 WHERE id=?1",
                    [device_id],
                );
            }
        }
        "usage_report" => {
            let p = &env["payload"];
            let date = p["date"].as_str().unwrap_or("");
            if !date.is_empty() {
                if let Some(stats) = p["stats"].as_array() {
                    let conn = st.db.lock().unwrap();
                    for s in stats {
                        let pkg = s["package"].as_str().unwrap_or("");
                        if pkg.is_empty() {
                            continue;
                        }
                        let _ = conn.execute(
                            "INSERT INTO usage_daily(device_id,date,package_name,foreground_ms,launch_count)
                             VALUES(?1,?2,?3,?4,?5)
                             ON CONFLICT(device_id,date,package_name)
                             DO UPDATE SET foreground_ms=excluded.foreground_ms, launch_count=excluded.launch_count",
                            rusqlite::params![
                                device_id, date, pkg,
                                s["foregroundMs"].as_i64().unwrap_or(0),
                                s["launchCount"].as_i64().unwrap_or(0),
                            ],
                        );
                    }
                }
            }
        }
        "cmd_ack" => {
            tracing::debug!(device = %device_id, "cmd ack");
        }
        "cmd_result" => {
            let p = &env["payload"];
            let cmd_id = p["commandId"].as_i64().unwrap_or(0);
            let status = p["status"].as_str().unwrap_or("failed");
            if status == "failed" {
                let conn = st.db.lock().unwrap();
                let _ = conn.execute(
                    "UPDATE commands SET status='failed', finished_at=?1 WHERE id=?2 AND status='pending'",
                    rusqlite::params![db::now(), cmd_id],
                );
                tracing::warn!(device = %device_id, cmd = cmd_id, reason = %p["reason"], "cmd failed");
            }
        }
        _ => {}
    }
    let conn = st.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE devices SET last_seen_at=?1 WHERE id=?2",
        rusqlite::params![now, device_id],
    );
}

fn set_status(st: &AppState, device_id: &str, status: &str) {
    let conn = st.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE devices SET status=?1, last_seen_at=?2 WHERE id=?3",
        rusqlite::params![status, db::now(), device_id],
    );
}

fn insert_event(st: &AppState, device_id: &str, etype: &str, data: Value, device_ts: Option<i64>) {
    let conn = st.db.lock().unwrap();
    let _ = conn.execute(
        "INSERT INTO events(device_id, type, payload_json, device_ts, server_ts) VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![device_id, etype, data.to_string(), device_ts, db::now()],
    );
}

pub async fn offline_checker(st: AppState) {
    let mut tick = tokio::time::interval(Duration::from_secs(15));
    loop {
        tick.tick().await;
        let stale: Vec<String> = {
            let conn = st.db.lock().unwrap();
            // 待机超过 48 小时无任何存活信号 → 视为离线（平板关机或 Agent 已死）
            let _ = conn.execute(
                "UPDATE devices SET status='offline' WHERE status='idle' AND last_seen_at < ?1",
                [db::now() - 48 * 3600],
            );
            let mut stmt = conn
                .prepare("SELECT id FROM devices WHERE status='online' AND last_seen_at < ?1")
                .unwrap();
            let rows = stmt
                .query_map([db::now() - 90], |r| r.get::<_, String>(0))
                .unwrap();
            rows.filter_map(|r| r.ok()).collect()
        };
        for id in stale {
            set_status(&st, &id, "offline");
            insert_event(&st, &id, "offline", json!({"reason":"heartbeat timeout"}), None);
            tracing::warn!(device = %id, "heartbeat timeout, marked offline");
        }
        crate::rules::on_offline_scan(&st);
        {
            let conn = st.db.lock().unwrap();
            let _ = conn.execute(
                "UPDATE commands SET status='expired', finished_at=?1 WHERE status='pending' AND created_at < ?2",
                rusqlite::params![db::now(), db::now() - 60],
            );
        }
    }
}