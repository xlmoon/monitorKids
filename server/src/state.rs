use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::mpsc;

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub login_attempts: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
    pub cmd_senders: Arc<Mutex<HashMap<String, mpsc::Sender<String>>>>,
    pub public_ws_url: String,
    pub public_base_url: String,
}

impl AppState {
    pub fn new(db: Connection, public_ws_url: String, public_base_url: String) -> Self {
        Self {
            db: Arc::new(Mutex::new(db)),
            login_attempts: Arc::new(Mutex::new(HashMap::new())),
            cmd_senders: Arc::new(Mutex::new(HashMap::new())),
            public_ws_url,
            public_base_url,
        }
    }
}