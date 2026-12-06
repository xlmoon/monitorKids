use crate::db;
use crate::state::AppState;
use serde_json::Value;

struct Rule {
    id: i64,
    kind: String,
    params: Value,
}

fn load_rules(st: &AppState, device_id: &str) -> Vec<Rule> {
    let conn = st.db.lock().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT id, kind, params_json FROM rules WHERE enabled=1 AND (device_id IS NULL OR device_id=?1)",
        )
        .unwrap();
    let rows = stmt
        .query_map([device_id], |r| {
            Ok(Rule {
                id: r.get(0)?,
                kind: r.get(1)?,
                params: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null),
            })
        })
        .unwrap();
    rows.filter_map(|r| r.ok()).collect()
}

fn now_minutes_cn() -> i64 {
    use chrono::{TimeZone, Timelike};
    let dt = chrono::FixedOffset::east_opt(8 * 3600)
        .unwrap()
        .timestamp_opt(db::now(), 0)
        .unwrap();
    dt.hour() as i64 * 60 + dt.minute() as i64
}

fn parse_hm(s: &str) -> Option<i64> {
    let mut it = s.split(':');
    let h: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    Some(h * 60 + m)
}

fn in_window(params: &Value) -> bool {
    let Some(start) = params["start"].as_str().and_then(parse_hm) else { return false };
    let Some(end) = params["end"].as_str().and_then(parse_hm) else { return false };
    let now = now_minutes_cn();
    if start <= end {
        now >= start && now < end
    } else {
        now >= start || now < end
    }
}

fn fire(st: &AppState, device_id: &str, rule: &Rule, message: String) {
    let conn = st.db.lock().unwrap();
    let last: Option<i64> = conn
        .query_row(
            "SELECT created_at FROM alerts WHERE device_id=?1 AND rule_id=?2 ORDER BY created_at DESC LIMIT 1",
            rusqlite::params![device_id, rule.id],
            |r| r.get(0),
        )
        .ok();
    if let Some(t) = last {
        if db::now() - t < 600 {
            return;
        }
    }
    let _ = conn.execute(
        "INSERT INTO alerts(device_id, rule_id, kind, message, created_at) VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![device_id, rule.id, rule.kind, message, db::now()],
    );
    tracing::info!(device = %device_id, rule = rule.id, "alert fired");
}

pub fn on_event(st: &AppState, device_id: &str, etype: &str, data: &Value) {
    for r in load_rules(st, device_id) {
        match r.kind.as_str() {
            "time_window" => {
                if matches!(etype, "screen_on" | "unlock" | "app_change") && in_window(&r.params) {
                    fire(
                        st,
                        device_id,
                        &r,
                        format!(
                            "禁止时段内使用设备（{}-{}）",
                            r.params["start"].as_str().unwrap_or("?"),
                            r.params["end"].as_str().unwrap_or("?")
                        ),
                    );
                }
            }
            "app_blacklist" => {
                if etype == "app_change" {
                    let pkg = data["package"].as_str().unwrap_or("");
                    let hit = r.params["packages"]
                        .as_array()
                        .map(|a| a.iter().any(|p| p.as_str() == Some(pkg)))
                        .unwrap_or(false);
                    if hit {
                        fire(st, device_id, &r, format!("打开黑名单应用：{pkg}"));
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn on_heartbeat(st: &AppState, device_id: &str) {
    let rules: Vec<Rule> = load_rules(st, device_id)
        .into_iter()
        .filter(|r| r.kind == "duration")
        .collect();
    if rules.is_empty() {
        return;
    }
    let (current_app, last_change): (String, i64) = {
        let conn = st.db.lock().unwrap();
        let app: String = conn
            .query_row(
                "SELECT COALESCE(current_app,'') FROM devices WHERE id=?1",
                [device_id],
                |r| r.get(0),
            )
            .unwrap_or_default();
        let ts: i64 = conn
            .query_row(
                "SELECT server_ts FROM events WHERE device_id=?1 AND type='app_change' ORDER BY server_ts DESC LIMIT 1",
                [device_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        (app, ts)
    };
    if current_app.is_empty() || current_app.contains("launcher") || last_change == 0 {
        return;
    }
    let elapsed_min = (db::now() - last_change) / 60;
    for r in rules {
        let limit = r.params["minutes"].as_i64().unwrap_or(0);
        let target = r.params["package"].as_str().unwrap_or("*");
        if limit > 0 && elapsed_min >= limit && (target == "*" || target == current_app) {
            fire(
                st,
                device_id,
                &r,
                format!("连续使用 {current_app} 已达 {elapsed_min} 分钟（上限 {limit}）"),
            );
        }
    }
}

pub fn on_offline_scan(st: &AppState) {
    struct Hit {
        rule_id: i64,
        device_id: String,
        minutes: i64,
        last_seen: i64,
    }
    let hits: Vec<Hit> = {
        let conn = st.db.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT r.id, r.device_id, r.params_json, d.id, d.last_seen_at
                 FROM rules r JOIN devices d ON (r.device_id IS NULL OR r.device_id = d.id)
                 WHERE r.enabled=1 AND r.kind='offline' AND d.status='offline'",
            )
            .unwrap();
        let rows = stmt
            .query_map([], |r| {
                let params: Value =
                    serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null);
                Ok(Hit {
                    rule_id: r.get(0)?,
                    device_id: r.get(3)?,
                    minutes: params["minutes"].as_i64().unwrap_or(10),
                    last_seen: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                })
            })
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };
    for h in hits {
        if h.last_seen > 0 && db::now() - h.last_seen >= h.minutes * 60 {
            let rule = Rule { id: h.rule_id, kind: "offline".into(), params: Value::Null };
            fire(
                st,
                &h.device_id,
                &rule,
                format!("设备离线超过 {} 分钟", h.minutes),
            );
        }
    }
}