use rusqlite::Connection;
use std::path::Path;

pub fn open(data_dir: &str) -> Connection {
    let conn = Connection::open(Path::new(data_dir).join("monitorkids.db")).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "synchronous", "NORMAL").unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    // 增量迁移：旧库补列（已存在则忽略）
    let _ = conn.execute("ALTER TABLE devices ADD COLUMN current_app TEXT", []);
    let _ = conn.execute("ALTER TABLE devices ADD COLUMN stream_until INTEGER NOT NULL DEFAULT 0", []);
    conn
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY,
    username TEXT UNIQUE NOT NULL,
    password_hash TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    expires_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    group_name TEXT NOT NULL DEFAULT '',
    token_hash TEXT NOT NULL,
    android_ver TEXT NOT NULL DEFAULT '',
    brand TEXT NOT NULL DEFAULT '',
    model TEXT NOT NULL DEFAULT '',
    agent_ver TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'offline',
    battery INTEGER,
    screen INTEGER,
    network TEXT,
    last_seen_at INTEGER,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY,
    device_id TEXT NOT NULL,
    type TEXT NOT NULL,
    payload_json TEXT NOT NULL DEFAULT '{}',
    device_ts INTEGER,
    server_ts INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_events_device_ts ON events(device_id, server_ts DESC);
CREATE TABLE IF NOT EXISTS usage_daily (
    device_id TEXT NOT NULL,
    date TEXT NOT NULL,
    package_name TEXT NOT NULL,
    foreground_ms INTEGER NOT NULL DEFAULT 0,
    launch_count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (device_id, date, package_name)
);
CREATE TABLE IF NOT EXISTS rules (
    id INTEGER PRIMARY KEY,
    device_id TEXT,
    kind TEXT NOT NULL,
    params_json TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS alerts (
    id INTEGER PRIMARY KEY,
    device_id TEXT NOT NULL,
    rule_id INTEGER,
    kind TEXT NOT NULL,
    message TEXT NOT NULL,
    media_id INTEGER,
    created_at INTEGER NOT NULL,
    read_at INTEGER
);
CREATE TABLE IF NOT EXISTS media (
    id INTEGER PRIMARY KEY,
    device_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    path TEXT NOT NULL,
    size INTEGER NOT NULL,
    device_ts INTEGER,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS commands (
    id INTEGER PRIMARY KEY,
    device_id TEXT NOT NULL,
    type TEXT NOT NULL,
    params_json TEXT NOT NULL DEFAULT '{}',
    status TEXT NOT NULL DEFAULT 'pending',
    created_at INTEGER NOT NULL,
    finished_at INTEGER
);
";

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn fmt_ts(ts: i64) -> String {
    use chrono::TimeZone;
    chrono::FixedOffset::east_opt(8 * 3600)
        .unwrap()
        .timestamp_opt(ts, 0)
        .unwrap()
        .format("%m-%d %H:%M:%S")
        .to_string()
}

pub fn rand_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn sha256_hex(s: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(s.as_bytes()))
}