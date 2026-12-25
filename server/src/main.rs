mod auth;
mod db;
mod maintenance;
mod rules;
mod state;
mod web;
mod ws;

use state::AppState;
use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let data_dir = std::env::var("MK_DATA_DIR").unwrap_or_else(|_| "data".into());
    std::fs::create_dir_all(&data_dir).unwrap();
    let conn = db::open(&data_dir);

    let admin_user = std::env::var("MK_ADMIN_USER").unwrap_or_else(|_| "admin".into());
    let admin_pass = std::env::var("MK_ADMIN_PASSWORD").ok();
    {
        use rusqlite::OptionalExtension;
        let exists: Option<i64> = conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .optional()
            .unwrap();
        if exists.unwrap_or(0) == 0 {
            let pass = admin_pass.unwrap_or_else(|| db::rand_hex(8));
            let hash = bcrypt::hash(&pass, bcrypt::DEFAULT_COST).unwrap();
            conn.execute(
                "INSERT INTO users(username, password_hash) VALUES(?1,?2)",
                rusqlite::params![admin_user, hash],
            )
            .unwrap();
            tracing::warn!("初始管理员已创建: 用户名={admin_user} 密码={pass} （仅本次启动显示，请记录）");
        }
    }

    let public_base = std::env::var("MK_PUBLIC_BASE_URL")
        .unwrap_or_else(|_| "https://localhost:8443".into());
    let public_ws_url = std::env::var("MK_PUBLIC_WS_URL").unwrap_or_else(|_| {
        public_base
            .replacen("https://", "wss://", 1)
            .replacen("http://", "ws://", 1)
            + "/ws/device"
    });
    let st = AppState::new(conn, public_ws_url, public_base);

    tokio::spawn(ws::offline_checker(st.clone()));
    tokio::spawn(maintenance::maintenance_loop(st.clone()));

    let app = axum::Router::new()
        .route("/static/app.css", axum::routing::get(|| async {
            (
                [(axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8")],
                include_str!("../static/app.css"),
            )
        }))
        .route("/login", axum::routing::get(auth::login_page).post(auth::login_post))
        .route("/logout", axum::routing::post(auth::logout))
        .route("/", axum::routing::get(web::overview))
        .route("/fragments/devices", axum::routing::get(web::devices_frag))
        .route("/devices/{id}", axum::routing::get(web::device_detail))
        .route("/enroll", axum::routing::get(web::enroll_page).post(web::enroll_post))
        .route("/rules", axum::routing::get(web::rules_page).post(web::rules_create))
        .route("/fragments/rule-form", axum::routing::get(web::rule_form_frag))
        .route("/rules/{id}/delete", axum::routing::post(web::rule_delete))
        .route("/rules/{id}/toggle", axum::routing::post(web::rule_toggle))
        .route("/alerts", axum::routing::get(web::alerts_page))
        .route("/alerts/{id}/read", axum::routing::post(web::alert_read))
        .route("/alerts/read-all", axum::routing::post(web::alerts_read_all))
        .route("/fragments/alert-badge", axum::routing::get(web::alert_badge))
        .route("/password", axum::routing::get(web::password_page).post(web::password_post))
        .route("/data", axum::routing::get(web::data_page))
        .route("/data/delete", axum::routing::post(web::data_delete))
        .route("/devices/{id}/commands", axum::routing::post(web::commands_create))
        .route("/fragments/media/{id}", axum::routing::get(web::media_frag))
        .route("/media/{id}", axum::routing::get(web::media_file))
        .route("/api/media/upload", axum::routing::post(web::media_upload))
        .route("/devices/{id}/stream", axum::routing::post(web::stream_action))
        .route("/stream/{id}", axum::routing::get(web::stream_page))
        .route("/fragments/stream/{id}", axum::routing::get(web::stream_frag))
        .route("/stream/frame/{id}", axum::routing::get(web::stream_frame_file))
        .route("/api/stream/frame", axum::routing::post(web::stream_frame_upload))
        .route("/api/alive", axum::routing::post(web::alive_ping))
        .route("/ws/device", axum::routing::get(ws::ws_handler))
        .with_state(st);

    let listen = std::env::var("MK_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&listen).await.unwrap();
    tracing::info!("monitorkids-server listening on {listen}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .unwrap();
}