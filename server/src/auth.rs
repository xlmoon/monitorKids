use crate::db;
use crate::state::AppState;
use askama::Template;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

const SESSION_COOKIE: &str = "mk_session";
const SESSION_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Template)]
#[template(path = "login.html")]
struct LoginTpl {
    error: String,
}

pub async fn login_page() -> Html<String> {
    Html(LoginTpl { error: String::new() }.render().unwrap())
}

#[derive(Deserialize)]
pub struct LoginForm {
    username: String,
    password: String,
}

pub async fn login_post(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Form(form): Form<LoginForm>,
) -> Response {
    let ip = addr.ip().to_string();
    {
        let mut attempts = st.login_attempts.lock().unwrap();
        let entry = attempts.entry(ip.clone()).or_insert((0, Instant::now()));
        if entry.1.elapsed() > Duration::from_secs(60) {
            *entry = (0, Instant::now());
        }
        if entry.0 >= 5 {
            return Html(
                LoginTpl { error: "尝试过于频繁，请 1 分钟后再试".into() }
                    .render()
                    .unwrap(),
            )
            .into_response();
        }
        entry.0 += 1;
    }

    let hash: Option<String> = {
        let conn = st.db.lock().unwrap();
        conn.query_row(
            "SELECT password_hash FROM users WHERE username = ?1",
            [&form.username],
            |r| r.get(0),
        )
        .ok()
    };

    let ok = hash
        .map(|h| bcrypt::verify(&form.password, &h).unwrap_or(false))
        .unwrap_or(false);

    if !ok {
        return Html(
            LoginTpl { error: "用户名或密码错误".into() }.render().unwrap(),
        )
        .into_response();
    }

    st.login_attempts.lock().unwrap().remove(&ip);
    let token = db::rand_hex(32);
    {
        let conn = st.db.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO sessions(token_hash, expires_at) VALUES(?1,?2)",
            rusqlite::params![db::sha256_hex(&token), db::now() + SESSION_TTL.as_secs() as i64],
        );
    }

    let cookie = format!(
        "{SESSION_COOKIE}={token}; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age={}",
        SESSION_TTL.as_secs()
    );
    (
        StatusCode::SEE_OTHER,
        [(header::SET_COOKIE, cookie), (header::LOCATION, "/".to_string())],
    )
        .into_response()
}

pub async fn logout(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(token) = session_token(&headers) {
        let conn = st.db.lock().unwrap();
        let _ = conn.execute("DELETE FROM sessions WHERE token_hash=?1", [db::sha256_hex(&token)]);
    }
    let cookie = format!("{SESSION_COOKIE}=; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=0");
    (
        StatusCode::SEE_OTHER,
        [(header::SET_COOKIE, cookie), (header::LOCATION, "/login".to_string())],
    )
        .into_response()
}

fn session_token(headers: &HeaderMap) -> Option<String> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    cookies.split(';').find_map(|c| {
        let c = c.trim();
        c.strip_prefix(&format!("{SESSION_COOKIE}=")).map(|v| v.to_string())
    })
}

pub fn check_session(st: &AppState, headers: &HeaderMap) -> bool {
    let Some(token) = session_token(headers) else { return false };
    let conn = st.db.lock().unwrap();
    let exp: Option<i64> = conn
        .query_row(
            "SELECT expires_at FROM sessions WHERE token_hash=?1",
            [db::sha256_hex(&token)],
            |r| r.get(0),
        )
        .ok();
    match exp {
        Some(e) if e > db::now() => true,
        Some(_) => {
            let _ = conn.execute("DELETE FROM sessions WHERE token_hash=?1", [db::sha256_hex(&token)]);
            false
        }
        None => false,
    }
}

pub struct Authed;

impl axum::extract::FromRequestParts<AppState> for Authed {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        st: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if check_session(st, &parts.headers) {
            Ok(Authed)
        } else {
            Err(Redirect::to("/login").into_response())
        }
    }
}