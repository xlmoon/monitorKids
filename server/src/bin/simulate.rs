// 模拟设备：用于 M0 验收与联调。用法：
// simulate ws://127.0.0.1:8080/ws/device <deviceId> <token> [心跳间隔秒=30]
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("用法: simulate <ws_url> <deviceId> <token> [interval_secs]");
        std::process::exit(1);
    }
    let url = &args[1];
    let device_id = &args[2];
    let token = &args[3];
    let stall = args.get(4).map(|s| s == "stall").unwrap_or(false);
    let interval: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(30);

    let (ws, _) = tokio_tungstenite::connect_async(url).await.expect("连接失败");
    let (mut sink, mut stream) = ws.split();

    let hello = json!({
        "v": 1, "type": "hello", "deviceId": device_id,
        "ts": chrono::Utc::now().timestamp(), "nonce": rand_hex(8),
        "payload": { "token": token }
    });
    sink.send(Message::text(hello.to_string())).await.unwrap();
    println!("已发送 hello，设备 {device_id}，心跳间隔 {interval}s");

    if stall {
        println!("stall 模式：保持连接但不发心跳，用于验证服务端超时判定");
        while let Some(msg) = stream.next().await {
            println!("收到服务端消息: {msg:?}");
        }
        return;
    }

    let apps = ["com.example.game", "com.android.settings", "com.example.video", "com.android.launcher"];
    let mut n: u64 = 0;
    let mut tick = tokio::time::interval(Duration::from_secs(interval));
    loop {
        tokio::select! {
            _ = tick.tick() => {
                n += 1;
                let hb = json!({
                    "v": 1, "type": "heartbeat", "deviceId": device_id,
                    "ts": chrono::Utc::now().timestamp(), "nonce": rand_hex(8),
                    "payload": {
                        "battery": 80 - (n % 30), "charging": n % 2 == 0,
                        "screen": true, "network": "wifi",
                        "androidVer": "13-simulated", "brand": "Simulated",
                        "model": "M0", "agentVer": "0.1.0"
                    }
                });
                if sink.send(Message::text(hb.to_string())).await.is_err() { break; }
                if n % 3 == 0 {
                    let app = apps[(n as usize / 3) % apps.len()];
                    let ev = json!({
                        "v": 1, "type": "event", "deviceId": device_id,
                        "ts": chrono::Utc::now().timestamp(), "nonce": rand_hex(8),
                        "payload": { "etype": "app_change", "deviceTs": chrono::Utc::now().timestamp(),
                                     "data": { "package": app } }
                    });
                    if sink.send(Message::text(ev.to_string())).await.is_err() { break; }
                }
                println!("heartbeat #{n}");
            }
            msg = stream.next() => {
                match msg {
                    Some(Ok(m)) => println!("收到服务端消息: {m}"),
                    _ => { println!("连接断开"); break; }
                }
            }
        }
    }
}

fn rand_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}