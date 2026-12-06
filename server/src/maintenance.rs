use crate::db;
use crate::state::AppState;
use std::time::Duration;

const MEDIA_RETENTION_DAYS: i64 = 30;

pub async fn maintenance_loop(st: AppState) {
    let mut tick = tokio::time::interval(Duration::from_secs(3600));
    loop {
        tick.tick().await;
        let cutoff = db::now() - MEDIA_RETENTION_DAYS * 86400;
        let paths: Vec<String> = {
            let conn = st.db.lock().unwrap();
            let mut stmt = conn
                .prepare("SELECT path FROM media WHERE created_at < ?1")
                .unwrap();
            let rows = stmt.query_map([cutoff], |r| r.get::<_, String>(0)).unwrap();
            let paths: Vec<String> = rows.filter_map(|r| r.ok()).collect();
            let _ = conn.execute("DELETE FROM media WHERE created_at < ?1", [cutoff]);
            let _ = conn.execute("DELETE FROM sessions WHERE expires_at < ?1", [db::now()]);
            paths
        };
        for p in &paths {
            let _ = std::fs::remove_file(p);
        }
        if !paths.is_empty() {
            tracing::info!(count = paths.len(), "expired media cleaned");
        }
    }
}