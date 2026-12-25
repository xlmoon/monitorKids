use crate::auth::Authed;
use crate::db;
use crate::state::AppState;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use serde::Deserialize;

struct DeviceView {
    id: String,
    name: String,
    status: String,
    battery: String,
    screen: String,
    network: String,
    last_seen: String,
    info: String,
    current_app: String,
}

struct EventView {
    time: String,
    etype: String,
    detail: String,
}

fn load_recent_alerts(st: &AppState, limit: i64) -> Vec<(String, String, String, bool)> {
    let conn = st.db.lock().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT a.message, COALESCE(d.name, a.device_id), datetime(a.created_at+8*3600,'unixepoch'), a.read_at IS NOT NULL
             FROM alerts a LEFT JOIN devices d ON d.id=a.device_id
             ORDER BY a.created_at DESC LIMIT ?1",
        )
        .unwrap();
    let rows = stmt
        .query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap();
    rows.filter_map(|r| r.ok()).collect()
}

struct UsageView {
    package: String,
    duration: String,
    launches: i64,
    pct: u32,
}

fn fmt_duration(ms: i64) -> String {
    let secs = ms / 1000;
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}小时{m}分")
    } else if m > 0 {
        format!("{m}分{s}秒")
    } else {
        format!("{s}秒")
    }
}

fn today_cn() -> String {
    use chrono::TimeZone;
    chrono::FixedOffset::east_opt(8 * 3600)
        .unwrap()
        .timestamp_opt(db::now(), 0)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string()
}

fn load_devices(st: &AppState) -> Vec<DeviceView> {
    let conn = st.db.lock().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT id, name, status, battery, screen, network, last_seen_at, brand, model, android_ver, current_app
             FROM devices ORDER BY CASE status WHEN 'offline' THEN 0 WHEN 'online' THEN 1 ELSE 2 END, name",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |r| {
            Ok(DeviceView {
                id: r.get(0)?,
                name: r.get(1)?,
                status: r.get(2)?,
                battery: r.get::<_, Option<i64>>(3)?.map(|v| format!("{v}%")).unwrap_or("-".into()),
                screen: match r.get::<_, Option<i64>>(4)? {
                    Some(1) => "亮屏".into(),
                    Some(0) => "灭屏".into(),
                    _ => "-".into(),
                },
                network: r.get::<_, Option<String>>(5)?.unwrap_or("-".into()),
                last_seen: r.get::<_, Option<i64>>(6)?.map(db::fmt_ts).unwrap_or("-".into()),
                info: format!(
                    "{} {} / Android {}",
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?
                ),
                current_app: r.get::<_, Option<String>>(10)?.unwrap_or("-".into()),
            })
        })
        .unwrap();
    rows.filter_map(|r| r.ok()).collect()
}

#[derive(Template)]
#[template(path = "overview.html")]
struct OverviewTpl {
    page: &'static str,
    devices: Vec<DeviceView>,
    n_total: usize,
    n_online: usize,
    n_idle: usize,
    n_offline: usize,
    n_alerts: i64,
    donut_style: String,
    recent_alerts: Vec<(String, String, String, bool)>,
}

pub async fn overview(_a: Authed, State(st): State<AppState>) -> Html<String> {
    let devices = load_devices(&st);
    let n_total = devices.len();
    let n_online = devices.iter().filter(|d| d.status == "online").count();
    let n_idle = devices.iter().filter(|d| d.status == "idle").count();
    let n_offline = devices.iter().filter(|d| d.status == "offline").count();
    let n_alerts: i64 = {
        let conn = st.db.lock().unwrap();
        conn.query_row("SELECT COUNT(*) FROM alerts WHERE read_at IS NULL", [], |r| r.get(0))
            .unwrap_or(0)
    };
    let total = (n_online + n_idle + n_offline).max(1) as f64;
    let p1 = n_online as f64 * 100.0 / total;
    let p2 = p1 + n_idle as f64 * 100.0 / total;
    let donut_style = format!(
        "conic-gradient(#34d399 0% {p1:.1}%, #7da3cf {p1:.1}% {p2:.1}%, #ff5d5d {p2:.1}% 100%)"
    );
    let recent_alerts = load_recent_alerts(&st, 6);
    Html(
        OverviewTpl { page: "overview", devices, n_total, n_online, n_idle, n_offline, n_alerts, donut_style, recent_alerts }
            .render()
            .unwrap(),
    )
}

#[derive(Template)]
#[template(path = "devices_frag.html")]
struct DevicesFragTpl {
    devices: Vec<DeviceView>,
}

pub async fn devices_frag(_a: Authed, State(st): State<AppState>) -> Html<String> {
    Html(
        DevicesFragTpl { devices: load_devices(&st) }
            .render()
            .unwrap(),
    )
}

#[derive(Template)]
#[template(path = "device.html")]
struct DeviceTpl {
    page: &'static str,
    device: DeviceView,
    events: Vec<EventView>,
    usage: Vec<UsageView>,
    usage_date: String,
}

pub async fn device_detail(_a: Authed, State(st): State<AppState>, Path(id): Path<String>) -> Html<String> {
    let device = load_devices(&st).into_iter().find(|d| d.id == id);
    let Some(device) = device else {
        return Html("<h1>设备不存在</h1><a href='/'>返回</a>".into());
    };
    let events = {
        let conn = st.db.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT server_ts, type, payload_json FROM events WHERE device_id=?1
                 ORDER BY server_ts DESC LIMIT 100",
            )
            .unwrap();
        let rows = stmt
            .query_map([&id], |r| {
                Ok(EventView {
                    time: db::fmt_ts(r.get(0)?),
                    etype: r.get(1)?,
                    detail: r.get(2)?,
                })
            })
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };
    let usage_date = today_cn();
    let usage = {
        let conn = st.db.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT package_name, foreground_ms, launch_count FROM usage_daily
                 WHERE device_id=?1 AND date=?2 ORDER BY foreground_ms DESC LIMIT 30",
            )
            .unwrap();
        let rows = stmt
            .query_map(rusqlite::params![id, usage_date], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
            })
            .unwrap();
        let raw: Vec<(String, i64, i64)> = rows.filter_map(|r| r.ok()).collect();
        let max = raw.iter().map(|(_, ms, _)| *ms).max().unwrap_or(1).max(1);
        raw.into_iter()
            .map(|(package, ms, launches)| UsageView {
                package,
                duration: fmt_duration(ms),
                launches,
                pct: (ms * 100 / max) as u32,
            })
            .collect()
    };
    Html(DeviceTpl { page: "overview", device, events, usage, usage_date }.render().unwrap())
}

#[derive(Template)]
#[template(path = "enroll.html")]
struct EnrollTpl {
    page: &'static str,
    device_id: String,
    token: String,
    ws_url: String,
    created: bool,
}

pub async fn enroll_page(_a: Authed, State(st): State<AppState>) -> Html<String> {
    Html(
        EnrollTpl {
            page: "enroll",
            device_id: String::new(),
            token: String::new(),
            ws_url: st.public_ws_url.clone(),
            created: false,
        }
        .render()
        .unwrap(),
    )
}

#[derive(Deserialize)]
pub struct EnrollForm {
    name: String,
}

pub async fn enroll_post(_a: Authed, State(st): State<AppState>, Form(form): Form<EnrollForm>) -> Html<String> {
    let device_id = db::rand_hex(6);
    let token = db::rand_hex(16);
    {
        let conn = st.db.lock().unwrap();
        conn.execute(
            "INSERT INTO devices(id, name, token_hash, created_at) VALUES(?1,?2,?3,?4)",
            rusqlite::params![device_id, form.name.trim(), db::sha256_hex(&token), db::now()],
        )
        .unwrap();
    }
    Html(
        EnrollTpl {
            page: "enroll",
            device_id,
            token,
            ws_url: st.public_ws_url.clone(),
            created: true,
        }
        .render()
        .unwrap(),
    )
}
// ---------- 规则管理 ----------

struct DeviceOpt {
    id: String,
    name: String,
}

struct RuleView {
    id: i64,
    device_label: String,
    kind_label: String,
    params_desc: String,
    enabled: bool,
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "time_window" => "时段规则",
        "app_blacklist" => "应用黑名单",
        "duration" => "连续使用上限",
        "offline" => "离线告警",
        _ => "未知",
    }
}

fn device_opts(st: &AppState) -> Vec<DeviceOpt> {
    let conn = st.db.lock().unwrap();
    let mut stmt = conn.prepare("SELECT id, name FROM devices ORDER BY name").unwrap();
    let rows = stmt
        .query_map([], |r| Ok(DeviceOpt { id: r.get(0)?, name: r.get(1)? }))
        .unwrap();
    rows.filter_map(|r| r.ok()).collect()
}

#[derive(Template)]
#[template(path = "rules.html")]
struct RulesTpl {
    page: &'static str,
    rules: Vec<RuleView>,
    devices: Vec<DeviceOpt>,
    kind: String,
}

pub async fn rules_page(_a: Authed, State(st): State<AppState>) -> Html<String> {
    let devices = device_opts(&st);
    let rules = {
        let conn = st.db.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT id, device_id, kind, params_json, enabled FROM rules ORDER BY id DESC")
            .unwrap();
        let rows = stmt
            .query_map([], |r| {
                let dev_id: Option<String> = r.get(1)?;
                let kind: String = r.get(2)?;
                let params: serde_json::Value =
                    serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
                let desc = match kind.as_str() {
                    "time_window" => format!(
                        "{} - {}",
                        params["start"].as_str().unwrap_or("?"),
                        params["end"].as_str().unwrap_or("?")
                    ),
                    "app_blacklist" => params["packages"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|p| p.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default(),
                    "duration" => format!(
                        "{} 分钟（{}）",
                        params["minutes"].as_i64().unwrap_or(0),
                        params["package"].as_str().unwrap_or("*")
                    ),
                    "offline" => format!("{} 分钟", params["minutes"].as_i64().unwrap_or(0)),
                    _ => String::new(),
                };
                Ok(RuleView {
                    id: r.get(0)?,
                    device_label: dev_id.unwrap_or_else(|| "全局".into()),
                    kind_label: kind_label(&kind).into(),
                    params_desc: desc,
                    enabled: r.get::<_, i64>(4)? == 1,
                })
            })
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };
    Html(RulesTpl { page: "rules", rules, devices, kind: "time_window".into() }.render().unwrap())
}

#[derive(Template)]
#[template(path = "rule_form.html")]
struct RuleFormTpl {
    devices: Vec<DeviceOpt>,
    kind: String,
}

#[derive(Deserialize)]
pub struct KindQuery {
    kind: String,
}

pub async fn rule_form_frag(
    _a: Authed,
    State(st): State<AppState>,
    Query(q): Query<KindQuery>,
) -> Html<String> {
    Html(RuleFormTpl { devices: device_opts(&st), kind: q.kind }.render().unwrap())
}

#[derive(Deserialize)]
pub struct RuleForm {
    kind: String,
    device_id: String,
    start: Option<String>,
    end: Option<String>,
    packages: Option<String>,
    minutes: Option<String>,
    package: Option<String>,
}

pub async fn rules_create(_a: Authed, State(st): State<AppState>, Form(f): Form<RuleForm>) -> Redirect {
    use serde_json::json;
    let params = match f.kind.as_str() {
        "time_window" => json!({
            "start": f.start.unwrap_or_default(),
            "end": f.end.unwrap_or_default(),
        }),
        "app_blacklist" => json!({
            "packages": f.packages.unwrap_or_default()
                .split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>(),
        }),
        "duration" => json!({
            "minutes": f.minutes.and_then(|s| s.parse::<i64>().ok()).unwrap_or(20),
            "package": f.package.filter(|s| !s.is_empty()).unwrap_or_else(|| "*".into()),
        }),
        "offline" => json!({
            "minutes": f.minutes.and_then(|s| s.parse::<i64>().ok()).unwrap_or(10),
        }),
        _ => return Redirect::to("/rules"),
    };
    let dev = if f.device_id.is_empty() { None } else { Some(f.device_id) };
    let conn = st.db.lock().unwrap();
    let _ = conn.execute(
        "INSERT INTO rules(device_id, kind, params_json, enabled) VALUES(?1,?2,?3,1)",
        rusqlite::params![dev, f.kind, params.to_string()],
    );
    Redirect::to("/rules")
}

pub async fn rule_delete(_a: Authed, State(st): State<AppState>, Path(id): Path<i64>) -> Redirect {
    let conn = st.db.lock().unwrap();
    let _ = conn.execute("DELETE FROM rules WHERE id=?1", [id]);
    Redirect::to("/rules")
}

pub async fn rule_toggle(_a: Authed, State(st): State<AppState>, Path(id): Path<i64>) -> Redirect {
    let conn = st.db.lock().unwrap();
    let _ = conn.execute("UPDATE rules SET enabled = 1 - enabled WHERE id=?1", [id]);
    Redirect::to("/rules")
}

// ---------- 告警中心 ----------

struct AlertView {
    id: i64,
    device_name: String,
    kind_label: String,
    message: String,
    time: String,
    read: bool,
}

#[derive(Template)]
#[template(path = "alerts.html")]
struct AlertsTpl {
    page: &'static str,
    alerts: Vec<AlertView>,
}

pub async fn alerts_page(_a: Authed, State(st): State<AppState>) -> Html<String> {
    let alerts = {
        let conn = st.db.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT a.id, COALESCE(d.name, a.device_id), a.kind, a.message, a.created_at, a.read_at
                 FROM alerts a LEFT JOIN devices d ON d.id = a.device_id
                 ORDER BY a.created_at DESC LIMIT 200",
            )
            .unwrap();
        let rows = stmt
            .query_map([], |r| {
                Ok(AlertView {
                    id: r.get(0)?,
                    device_name: r.get(1)?,
                    kind_label: kind_label(&r.get::<_, String>(2)?).into(),
                    message: r.get(3)?,
                    time: db::fmt_ts(r.get(4)?),
                    read: r.get::<_, Option<i64>>(5)?.is_some(),
                })
            })
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };
    Html(AlertsTpl { page: "alerts", alerts }.render().unwrap())
}

pub async fn alert_read(_a: Authed, State(st): State<AppState>, Path(id): Path<i64>) -> Redirect {
    let conn = st.db.lock().unwrap();
    let _ = conn.execute("UPDATE alerts SET read_at=?1 WHERE id=?2", rusqlite::params![db::now(), id]);
    Redirect::to("/alerts")
}

pub async fn alerts_read_all(_a: Authed, State(st): State<AppState>) -> Redirect {
    let conn = st.db.lock().unwrap();
    let _ = conn.execute("UPDATE alerts SET read_at=?1 WHERE read_at IS NULL", [db::now()]);
    Redirect::to("/alerts")
}

pub async fn alert_badge(_a: Authed, State(st): State<AppState>) -> Html<String> {
    let n: i64 = {
        let conn = st.db.lock().unwrap();
        conn.query_row("SELECT COUNT(*) FROM alerts WHERE read_at IS NULL", [], |r| r.get(0))
            .unwrap_or(0)
    };
    Html(if n > 0 { format!("<span class=\"count\">{n}</span>") } else { String::new() })
}

// ---------- 修改密码 ----------

#[derive(Template)]
#[template(path = "password.html")]
struct PasswordTpl {
    page: &'static str,
    error: String,
    success: String,
}

pub async fn password_page(_a: Authed) -> Html<String> {
    Html(PasswordTpl { page: "password", error: String::new(), success: String::new() }.render().unwrap())
}

#[derive(Deserialize)]
pub struct PasswordForm {
    current: String,
    new: String,
    confirm: String,
}

pub async fn password_post(_a: Authed, State(st): State<AppState>, Form(f): Form<PasswordForm>) -> Html<String> {
    let fail = |msg: &str| {
        Html(PasswordTpl { page: "password", error: msg.into(), success: String::new() }.render().unwrap())
    };
    if f.new.len() < 8 {
        return fail("新密码至少 8 位");
    }
    if f.new != f.confirm {
        return fail("两次输入的新密码不一致");
    }
    let hash: String = {
        let conn = st.db.lock().unwrap();
        match conn.query_row("SELECT password_hash FROM users WHERE username='admin'", [], |r| r.get(0)) {
            Ok(h) => h,
            Err(_) => return fail("用户不存在"),
        }
    };
    if !bcrypt::verify(&f.current, &hash).unwrap_or(false) {
        return fail("当前密码错误");
    }
    let new_hash = bcrypt::hash(&f.new, bcrypt::DEFAULT_COST).unwrap();
    let conn = st.db.lock().unwrap();
    let _ = conn.execute("UPDATE users SET password_hash=?1 WHERE username='admin'", [&new_hash]);
    Html(PasswordTpl { page: "password", error: String::new(), success: "密码已修改".into() }.render().unwrap())
}

// ---------- 指令与媒体（M4） ----------

#[derive(Deserialize)]
pub struct CommandForm {
    #[serde(rename = "type")]
    cmd_type: String,
    lens: Option<String>,
}

pub async fn commands_create(
    _a: Authed,
    State(st): State<AppState>,
    Path(device_id): Path<String>,
    Form(f): Form<CommandForm>,
) -> Redirect {
    use serde_json::json;
    if !matches!(f.cmd_type.as_str(), "screenshot" | "photo") {
        return Redirect::to(&format!("/devices/{device_id}"));
    }
    let upload_token = db::rand_hex(16);
    let cmd_id: i64 = {
        let conn = st.db.lock().unwrap();
        conn.execute(
            "INSERT INTO commands(device_id, type, params_json, status, created_at) VALUES(?1,?2,?3,'pending',?4)",
            rusqlite::params![device_id, f.cmd_type, json!({"uploadToken": upload_token}).to_string(), db::now()],
        )
        .unwrap();
        conn.last_insert_rowid()
    };
    let msg = json!({
        "v": 1, "type": "cmd", "deviceId": device_id,
        "ts": db::now(), "nonce": db::rand_hex(8),
        "payload": {
            "commandId": cmd_id,
            "cmdType": f.cmd_type,
            "lens": f.lens.unwrap_or_else(|| "back".into()),
            "uploadToken": upload_token,
            "uploadUrl": format!("{}/api/media/upload", st.public_base_url),
        }
    })
    .to_string();
    let sent = {
        let senders = st.cmd_senders.lock().unwrap();
        match senders.get(&device_id) {
            Some(tx) => tx.try_send(msg).is_ok(),
            None => false,
        }
    };
    if !sent {
        let conn = st.db.lock().unwrap();
        let _ = conn.execute(
            "UPDATE commands SET status='failed', finished_at=?1 WHERE id=?2",
            rusqlite::params![db::now(), cmd_id],
        );
    }
    Redirect::to(&format!("/devices/{device_id}"))
}

pub async fn media_upload(
    State(st): State<AppState>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let token = headers
        .get("X-Upload-Token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if token.is_empty() || body.is_empty() || body.len() > 10 * 1024 * 1024 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let cmd: Option<(i64, String, String)> = {
        let conn = st.db.lock().unwrap();
        conn.query_row(
            "SELECT id, device_id, type FROM commands WHERE params_json LIKE ?1 AND status='pending'",
            [format!("%{token}%")],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok()
    };
    let Some((cmd_id, device_id, kind)) = cmd else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let date = today_cn();
    let dir = std::path::Path::new(&std::env::var("MK_DATA_DIR").unwrap_or_else(|_| "data".into()))
        .join("media")
        .join(&device_id)
        .join(&date);
    if std::fs::create_dir_all(&dir).is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let fname = format!("{}.webp", db::rand_hex(8));
    let path = dir.join(&fname);
    if std::fs::write(&path, &body).is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let conn = st.db.lock().unwrap();
    let _ = conn.execute(
        "INSERT INTO media(device_id, kind, path, size, created_at) VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![device_id, kind, path.to_string_lossy(), body.len() as i64, db::now()],
    );
    let _ = conn.execute(
        "UPDATE commands SET status='done', finished_at=?1 WHERE id=?2",
        rusqlite::params![db::now(), cmd_id],
    );
    tracing::info!(device = %device_id, kind = %kind, size = body.len(), "media uploaded");
    StatusCode::OK.into_response()
}

pub async fn media_file(
    _a: Authed,
    State(st): State<AppState>,
    Path(id): Path<i64>,
) -> axum::response::Response {
    use axum::http::{header, StatusCode};
    use axum::response::IntoResponse;
    let path: Option<String> = {
        let conn = st.db.lock().unwrap();
        conn.query_row("SELECT path FROM media WHERE id=?1", [id], |r| r.get(0)).ok()
    };
    let Some(path) = path else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match std::fs::read(&path) {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/webp")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

struct MediaView {
    id: i64,
    kind_label: String,
    time: String,
}

struct CmdView {
    kind_label: String,
    status: String,
    time: String,
}

#[derive(Template)]
#[template(path = "media_frag.html")]
struct MediaFragTpl {
    device_id: String,
    media: Vec<MediaView>,
    cmds: Vec<CmdView>,
}

pub async fn media_frag(
    _a: Authed,
    State(st): State<AppState>,
    Path(device_id): Path<String>,
) -> Html<String> {
    let (media, cmds) = {
        let conn = st.db.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT id, kind, created_at FROM media WHERE device_id=?1 ORDER BY created_at DESC LIMIT 12")
            .unwrap();
        let media: Vec<MediaView> = stmt
            .query_map([&device_id], |r| {
                Ok(MediaView {
                    id: r.get(0)?,
                    kind_label: if r.get::<_, String>(1)? == "screenshot" { "截图".into() } else { "照片".into() },
                    time: db::fmt_ts(r.get(2)?),
                })
            })
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        let mut stmt = conn
            .prepare("SELECT type, status, created_at FROM commands WHERE device_id=?1 ORDER BY created_at DESC LIMIT 5")
            .unwrap();
        let cmds: Vec<CmdView> = stmt
            .query_map([&device_id], |r| {
                Ok(CmdView {
                    kind_label: if r.get::<_, String>(0)? == "screenshot" { "截图".into() } else { "拍照".into() },
                    status: r.get(1)?,
                    time: db::fmt_ts(r.get(2)?),
                })
            })
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        (media, cmds)
    };
    Html(MediaFragTpl { device_id, media, cmds }.render().unwrap())
}

// ---------- 实时屏幕（1fps 截图流） ----------

#[derive(Deserialize)]
pub struct StreamForm {
    action: String,
}

pub async fn stream_action(
    _a: Authed,
    State(st): State<AppState>,
    Path(device_id): Path<String>,
    Form(f): Form<StreamForm>,
) -> Redirect {
    use serde_json::json;
    let start = f.action == "start";
    let until = if start { db::now() + 300 } else { 0 };
    {
        let conn = st.db.lock().unwrap();
        let _ = conn.execute(
            "UPDATE devices SET stream_until=?1 WHERE id=?2",
            rusqlite::params![until, device_id],
        );
    }
    let msg = json!({
        "v": 1, "type": "cmd", "deviceId": device_id,
        "ts": db::now(), "nonce": db::rand_hex(8),
        "payload": { "cmdType": "stream", "action": f.action, "maxSec": 300 }
    })
    .to_string();
    let senders = st.cmd_senders.lock().unwrap();
    if let Some(tx) = senders.get(&device_id) {
        let _ = tx.try_send(msg);
    }
    Redirect::to(&format!("/stream/{device_id}"))
}

pub async fn stream_frame_upload(
    State(st): State<AppState>,
    headers: axum::http::HeaderMap,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let device_id = q.get("device").cloned().unwrap_or_default();
    let token = headers.get("X-Device-Token").and_then(|v| v.to_str().ok()).unwrap_or("");
    if body.is_empty() || body.len() > 2 * 1024 * 1024 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let ok: bool = {
        let conn = st.db.lock().unwrap();
        conn.query_row(
            "SELECT token_hash, stream_until FROM devices WHERE id=?1",
            [&device_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )
        .map(|(h, until)| h == db::sha256_hex(token) && until > db::now())
        .unwrap_or(false)
    };
    if !ok {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let dir = std::path::Path::new(&std::env::var("MK_DATA_DIR").unwrap_or_else(|_| "data".into())).join("stream");
    if std::fs::create_dir_all(&dir).is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let tmp = dir.join(format!(".{device_id}.tmp"));
    let dst = dir.join(format!("{device_id}.webp"));
    if std::fs::write(&tmp, &body).is_err() || std::fs::rename(&tmp, &dst).is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    StatusCode::OK.into_response()
}

pub async fn stream_frame_file(
    _a: Authed,
    State(st): State<AppState>,
    Path(device_id): Path<String>,
) -> axum::response::Response {
    use axum::http::{header, StatusCode};
    use axum::response::IntoResponse;
    let path = std::path::Path::new(&std::env::var("MK_DATA_DIR").unwrap_or_else(|_| "data".into()))
        .join("stream")
        .join(format!("{device_id}.webp"));
    match std::fs::read(&path) {
        Ok(bytes) => (
            [(header::CONTENT_TYPE, "image/webp"), (header::CACHE_CONTROL, "no-store")],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Template)]
#[template(path = "stream.html")]
struct StreamTpl {
    device_id: String,
    device_name: String,
}

pub async fn stream_page(_a: Authed, State(st): State<AppState>, Path(device_id): Path<String>) -> Html<String> {
    let name: String = {
        let conn = st.db.lock().unwrap();
        conn.query_row("SELECT name FROM devices WHERE id=?1", [&device_id], |r| r.get(0))
            .unwrap_or_else(|_| device_id.clone())
    };
    Html(StreamTpl { device_id, device_name: name }.render().unwrap())
}

#[derive(Template)]
#[template(path = "stream_frag.html")]
struct StreamFragTpl {
    device_id: String,
    active: bool,
    ts: i64,
}

pub async fn stream_frag(_a: Authed, State(st): State<AppState>, Path(device_id): Path<String>) -> Html<String> {
    let until: i64 = {
        let conn = st.db.lock().unwrap();
        conn.query_row("SELECT stream_until FROM devices WHERE id=?1", [&device_id], |r| r.get(0))
            .unwrap_or(0)
    };
    Html(
        StreamFragTpl { device_id, active: until > db::now(), ts: db::now() }
            .render()
            .unwrap(),
    )
}

// ---------- 历史数据管理 ----------

#[derive(Template)]
#[template(path = "data.html")]
struct DataTpl {
    page: &'static str,
    devices: Vec<DeviceOpt>,
    result: String,
}

pub async fn data_page(_a: Authed, State(st): State<AppState>) -> Html<String> {
    Html(DataTpl { page: "data", devices: device_opts(&st), result: String::new() }.render().unwrap())
}

#[derive(Deserialize)]
pub struct DataDeleteForm {
    device_id: String,
    start: String,
    end: String,
    #[serde(default)]
    types: Vec<String>,
    confirm: Option<String>,
}

fn parse_cn_dt(s: &str) -> Option<i64> {
    let ndt = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok()?;
    use chrono::TimeZone;
    Some(
        chrono::FixedOffset::east_opt(8 * 3600)?
            .from_local_datetime(&ndt)
            .single()?
            .timestamp(),
    )
}

pub async fn data_delete(_a: Authed, State(st): State<AppState>, body: String) -> Html<String> {
    let pairs: Vec<(String, String)> = serde_urlencoded::from_str(&body).unwrap_or_default();
    let get = |k: &str| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let f = DataDeleteForm {
        device_id: get("device_id"),
        start: get("start"),
        end: get("end"),
        types: pairs.iter().filter(|(k, _)| k == "types").map(|(_, v)| v.clone()).collect(),
        confirm: pairs.iter().find(|(k, _)| k == "confirm").map(|(_, v)| v.clone()),
    };
    let fail = |msg: &str| {
        Html(DataTpl { page: "data", devices: device_opts(&st), result: msg.into() }.render().unwrap())
    };
    if f.confirm.as_deref() != Some("yes") {
        return fail("未勾选确认，未执行删除");
    }
    let Some(start) = parse_cn_dt(&f.start) else { return fail("开始时间格式错误") };
    let Some(end) = parse_cn_dt(&f.end) else { return fail("结束时间格式错误") };
    if end < start {
        return fail("结束时间早于开始时间");
    }
    if f.types.is_empty() {
        return fail("未选择任何数据类型");
    }
    let dev_filter = if f.device_id.is_empty() { None } else { Some(f.device_id.clone()) };
    let mut report = Vec::new();
    let mut media_paths: Vec<String> = Vec::new();

    let conn = st.db.lock().unwrap();
    for t in &f.types {
        let sql = match t.as_str() {
            "events" => "DELETE FROM events WHERE server_ts BETWEEN ?1 AND ?2",
            "usage" => "DELETE FROM usage_daily WHERE date BETWEEN ?1 AND ?2",
            "media" => "DELETE FROM media WHERE created_at BETWEEN ?1 AND ?2",
            "alerts" => "DELETE FROM alerts WHERE created_at BETWEEN ?1 AND ?2",
            "commands" => "DELETE FROM commands WHERE created_at BETWEEN ?1 AND ?2",
            _ => continue,
        };
        let n = if t == "usage" {
            use chrono::TimeZone;
            let off = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
            let d1 = off.timestamp_opt(start, 0).unwrap().format("%Y-%m-%d").to_string();
            let d2 = off.timestamp_opt(end, 0).unwrap().format("%Y-%m-%d").to_string();
            match &dev_filter {
                Some(d) => conn.execute(
                    "DELETE FROM usage_daily WHERE date BETWEEN ?1 AND ?2 AND device_id=?3",
                    rusqlite::params![d1, d2, d],
                ),
                None => conn.execute(
                    "DELETE FROM usage_daily WHERE date BETWEEN ?1 AND ?2",
                    rusqlite::params![d1, d2],
                ),
            }
        } else {
            if t == "media" {
                let mut stmt = match &dev_filter {
                    Some(d) => conn.prepare("SELECT path FROM media WHERE created_at BETWEEN ?1 AND ?2 AND device_id=?3").unwrap(),
                    None => conn.prepare("SELECT path FROM media WHERE created_at BETWEEN ?1 AND ?2").unwrap(),
                };
                media_paths = match &dev_filter {
                    Some(d) => stmt.query_map(rusqlite::params![start, end, d], |r| r.get::<_, String>(0)).unwrap().filter_map(|r| r.ok()).collect(),
                    None => stmt.query_map(rusqlite::params![start, end], |r| r.get::<_, String>(0)).unwrap().filter_map(|r| r.ok()).collect(),
                };
            }
            match &dev_filter {
                Some(d) => conn.execute(
                    &format!("{sql} AND device_id=?3"),
                    rusqlite::params![start, end, d],
                ),
                None => conn.execute(sql, rusqlite::params![start, end]),
            }
        };
        report.push(format!("{t}: {} 条", n.unwrap_or(0)));
    }
    drop(conn);
    let files = media_paths.len();
    for p in &media_paths {
        let _ = std::fs::remove_file(p);
    }
    if files > 0 {
        report.push(format!("媒体文件: {files} 个"));
    }
    tracing::warn!(?f.types, device = ?dev_filter, "history data deleted");
    Html(
        DataTpl {
            page: "data",
            devices: device_opts(&st),
            result: format!("已删除 → {}", report.join("；")),
        }
        .render()
        .unwrap(),
    )
}

// ---------- 存活 ping（灭屏期间闹钟触发的 HTTP 上报） ----------

pub async fn alive_ping(
    State(st): State<AppState>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let device_id = {
        let raw = headers.get("X-Device-Id").and_then(|v| v.to_str().ok()).unwrap_or("");
        if !raw.is_empty() {
            raw.to_string()
        } else {
            serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v["deviceId"].as_str().map(String::from))
                .unwrap_or_default()
        }
    };
    let token = headers.get("X-Device-Token").and_then(|v| v.to_str().ok()).unwrap_or("");
    if device_id.is_empty() || token.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let conn = st.db.lock().unwrap();
    let ok = conn
        .query_row(
            "SELECT token_hash FROM devices WHERE id=?1",
            [&device_id],
            |r| r.get::<_, String>(0),
        )
        .map(|h| h == db::sha256_hex(token))
        .unwrap_or(false);
    if !ok {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let _ = conn.execute(
        "UPDATE devices SET last_seen_at=?1, battery=COALESCE(?2,battery), screen=COALESCE(?3,screen) WHERE id=?4",
        rusqlite::params![
            db::now(),
            v["battery"].as_i64(),
            v["screen"].as_bool().map(|b| b as i64),
            device_id,
        ],
    );
    let _ = conn.execute(
        "INSERT INTO events(device_id, type, payload_json, server_ts) VALUES(?1,'alive',?2,?3)",
        rusqlite::params![device_id, v.to_string(), db::now()],
    );
    StatusCode::OK.into_response()
}
