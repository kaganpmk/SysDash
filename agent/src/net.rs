//! WebSocket istemcisi + yeniden bağlanma (PROTOCOL.md §1, §2, §4).
//!
//! Akış:
//! ```text
//! bağlan (wss://…/ws?role=host&code=NNNNNN)
//!   röle {"type":"auth_need"}      → nonce üret → {"type":"auth_challenge","nonce":…}
//!   röle {"type":"auth_proof",…}   → HMAC doğrula → {"type":"auth_result","ok":true|false}
//!   ok:true olana kadar TEK KARE YOK; sonra saniyede bir kare
//! ```
//!
//! Bağlantı koparsa 1, 2, 4, 8, 15, 15… sn üstel geri çekilme; kod değişmez.
//!
//! TLS: Windows'ta `native-tls` = **SChannel** (OpenSSL yok, C derleyicisi yok).
//! `rustls` denendi; bu makinede `cc1.exe` bozuk olduğu için `ring` derlenemiyor
//! (bkz. kart özeti), bu yüzden SChannel'a düşüldü.

use std::io;
use std::net::TcpStream;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{connect, Message, WebSocket};

use crate::auth;
use crate::code;
use crate::config;
use crate::sensors;

/// Varsayılan röle ucu (PROTOCOL §1).
pub const DEFAULT_RELAY_URL: &str = "wss://sysdash.alperpamuk.me/ws";

/// Üstel geri çekilme basamakları (sn): 1, 2, 4, 8, 15, 15…
const BACKOFF_SECS: [u64; 5] = [1, 2, 4, 8, 15];

/// Okuma yoklama aralığı: 1 Hz döngüyü bloklamadan gelen mesajları toplar.
const READ_POLL: Duration = Duration::from_millis(50);

/// PROTOCOL §2: nonce 60 sn sonra geçersiz.
const NONCE_TTL: Duration = Duration::from_secs(60);

/// Kare aralığı (PROTOCOL §3: saniyede bir).
const FRAME_INTERVAL: Duration = Duration::from_secs(1);

static START: OnceLock<Instant> = OnceLock::new();

fn log(msg: &str) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    crate::log_line(&format!("[sysdash +{t:6.1}s] {msg}"));
}

/// Röle ucunu çözer: **ortam > config > varsayılan**.
pub fn relay_url() -> String {
    if let Ok(v) = std::env::var("SYSDASH_RELAY_URL") {
        let v = v.trim();
        if !v.is_empty() {
            return v.to_string();
        }
    }
    if let Some(v) = config::load().relay_url {
        let v = v.trim().to_string();
        if !v.is_empty() {
            return v;
        }
    }
    DEFAULT_RELAY_URL.to_string()
}

/// `base` + `?role=host&code=NNNNNN` (base'de zaten `?` varsa `&`).
fn endpoint(base: &str, code: &str) -> String {
    let sep = if base.contains('?') { '&' } else { '?' };
    format!("{base}{sep}role=host&code={code}")
}

/// Ajanın ana döngüsü: bağlan → doğrula → 1 Hz kare; kopunca geri çekil.
pub fn run() -> Result<(), String> {
    let key = match config::load_key() {
        Some(k) => k,
        None => {
            log("şifre belirlenmemiş, --set-password ile belirleyin");
            return Err("şifre belirlenmemiş, --set-password".to_string());
        }
    };

    let code = code::code();
    let url = endpoint(&relay_url(), &code);
    log(&format!("kod {code} · röle {url}"));

    let mut sensors = sensors::Sensors::new();
    sensors.warm_up(Duration::from_millis(400));

    let mut attempt = 0usize;
    loop {
        match session(&url, &key, &mut sensors) {
            // Oturum doğrulandıysa geri çekilmeyi sıfırla: kopma sonrası ilk
            // bekleme yine 1 sn olur (1, 2, 4, …).
            Ok(true) => attempt = 0,
            Ok(false) => {}
            Err(e) => log(&format!("bağlantı hatası: {e}")),
        }

        let wait = BACKOFF_SECS[attempt.min(BACKOFF_SECS.len() - 1)];
        attempt = (attempt + 1).min(BACKOFF_SECS.len() - 1);
        log(&format!("{wait} sn sonra yeniden bağlanılacak"));
        std::thread::sleep(Duration::from_secs(wait));
    }
}

/// Tek bir bağlantı oturumu. Dönüş: oturum boyunca kimlik doğrulaması geçildi mi.
fn session(url: &str, key: &[u8; 32], sensors: &mut sensors::Sensors) -> Result<bool, String> {
    let (mut ws, _resp) = connect(url).map_err(|e| format!("connect: {e}"))?;
    set_read_timeout(&ws, Some(READ_POLL)).map_err(|e| format!("read timeout: {e}"))?;
    log("bağlandı, kimlik doğrulaması bekleniyor");

    let mut nonces: Vec<(String, Instant)> = Vec::new();
    let mut authed = false;
    let mut ever_authed = false;
    let mut next_frame = Instant::now();

    loop {
        match ws.read() {
            Ok(Message::Text(text)) => {
                if let Some(ok) = handle_text(text.as_str(), &mut ws, key, &mut nonces)? {
                    if ok {
                        authed = true;
                        ever_authed = true;
                        next_frame = Instant::now();
                        log("kimlik doğrulandı, kare akışı başlıyor");
                    } else {
                        log("kimlik doğrulanamadı, kare gönderilmiyor");
                    }
                }
            }
            Ok(Message::Close(frame)) => {
                log(&format!("röle kapattı: {}", describe_close(&frame)));
                return Ok(ever_authed);
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if is_timeout(&e) => {}
            Err(tungstenite::Error::ConnectionClosed) | Err(tungstenite::Error::AlreadyClosed) => {
                log("bağlantı kapandı");
                return Ok(ever_authed);
            }
            Err(e) => return Err(format!("okuma: {e}")),
        }

        // ok:true olana kadar tek kare bile gönderilmez.
        if authed && Instant::now() >= next_frame {
            let frame = sensors.frame().to_json();
            ws.send(Message::text(frame))
                .map_err(|e| format!("gönderim: {e}"))?;
            next_frame += FRAME_INTERVAL;
            let now = Instant::now();
            if next_frame < now {
                next_frame = now;
            }
        }
    }
}

/// Röleden gelen tek bir metin mesajını işler.
///
/// Dönüş: `Some(ok)` yalnız `auth_proof` işlendiğinde (kimlik doğrulama kararı).
fn handle_text(
    raw: &str,
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    key: &[u8; 32],
    nonces: &mut Vec<(String, Instant)>,
) -> Result<Option<bool>, String> {
    let msg: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let kind = msg.get("type").and_then(Value::as_str).unwrap_or("");

    match kind {
        "auth_need" => {
            let nonce = auth::new_nonce()?;
            nonces.push((nonce.clone(), Instant::now()));
            send_json(ws, json!({ "type": "auth_challenge", "nonce": nonce }))?;
            log(&format!("auth_need → challenge {nonce}"));
            Ok(None)
        }
        "auth_proof" => {
            let proof = msg.get("proof").and_then(Value::as_str).unwrap_or("");
            let now = Instant::now();
            nonces.retain(|(_, at)| now.duration_since(*at) < NONCE_TTL);

            // Birden çok bekleyen viewer olabilir; en yeni nonce'tan geriye doğru dene.
            let mut matched: Option<usize> = None;
            for (i, (nonce, _)) in nonces.iter().enumerate().rev() {
                if auth::verify_proof(key, nonce, proof) {
                    matched = Some(i);
                    break;
                }
            }
            let ok = matched.is_some();
            if let Some(i) = matched {
                nonces.remove(i); // tek kullanımlık
            }

            send_json(ws, json!({ "type": "auth_result", "ok": ok }))?;
            log(&format!("auth_proof → auth_result ok={ok}"));
            Ok(Some(ok))
        }
        "viewer_joined" => {
            log("viewer katıldı");
            Ok(None)
        }
        "viewer_left" => {
            log("viewer ayrıldı");
            Ok(None)
        }
        "auth_failed" => {
            log("röle: auth_failed");
            Ok(None)
        }
        "waiting" => {
            log("röle: waiting");
            Ok(None)
        }
        other => {
            log(&format!("bilinmeyen mesaj tipi: {other:?}"));
            Ok(None)
        }
    }
}

fn send_json(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>, v: Value) -> Result<(), String> {
    ws.send(Message::text(v.to_string()))
        .map_err(|e| format!("gönderim: {e}"))
}

/// Alt sokete okuma zaman aşımı koyar (1 Hz döngü bloklanmasın).
fn set_read_timeout(
    ws: &WebSocket<MaybeTlsStream<TcpStream>>,
    d: Option<Duration>,
) -> io::Result<()> {
    match ws.get_ref() {
        MaybeTlsStream::Plain(s) => s.set_read_timeout(d),
        MaybeTlsStream::NativeTls(s) => s.get_ref().set_read_timeout(d),
        _ => Ok(()),
    }
}

fn is_timeout(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn describe_close(frame: &Option<tungstenite::protocol::CloseFrame>) -> String {
    match frame {
        Some(f) => format!("{} {}", u16::from(f.code), f.reason),
        None => "sebep yok".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_appends_query() {
        assert_eq!(
            endpoint("wss://sysdash.alperpamuk.me/ws", "123456"),
            "wss://sysdash.alperpamuk.me/ws?role=host&code=123456"
        );
        assert_eq!(
            endpoint("ws://127.0.0.1:8787/ws?x=1", "123456"),
            "ws://127.0.0.1:8787/ws?x=1&role=host&code=123456"
        );
    }

    #[test]
    fn relay_url_env_wins() {
        // Ortam > config > varsayilan sirasi.
        std::env::set_var("SYSDASH_RELAY_URL", "ws://127.0.0.1:8787/ws");
        assert_eq!(relay_url(), "ws://127.0.0.1:8787/ws");
        std::env::set_var("SYSDASH_RELAY_URL", "   ");
        assert_ne!(relay_url(), "   ", "bos ortam degiskeni yok sayilmali");
        std::env::remove_var("SYSDASH_RELAY_URL");
    }
}
