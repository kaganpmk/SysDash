//! WebSocket istemcisi + yeniden bağlanma (PROTOCOL.md §1, §2, §4).
//!
//! Akış:
//! ```text
//! kullanıcı `Connect` → bağlan (wss://…/ws?role=host&code=NNNNNN)
//!   röle {"type":"auth_need"}      → nonce üret → {"type":"auth_challenge","nonce":…}
//!   röle {"type":"auth_proof",…}   → HMAC doğrula → {"type":"auth_result","ok":true|false}
//!   ok:true olana kadar TEK KARE YOK; sonra saniyede bir kare
//!   röle {"type":"viewer_joined"}  → viewer sayısı +1 → durum `Connected`
//!   röle {"type":"viewer_left"}    → viewer sayısı −1 → 2 dk sayacı başlar;
//!                                    son viewer gittiyse kare akışı DURUR
//! ```
//!
//! **Bağlı değilken hiçbir ağ trafiği yoktur**: `Connect` basılmadan WS açılmaz,
//! ping atılmaz (ping yalnız kare üretilirken, yani bağlıyken çalışır).
//!
//! **2 dakika kuralı:** bağlandıktan sonra 2 dk içinde viewer gelmezse ya da son
//! viewer ayrıldıktan sonra 2 dk boyunca kimse gelmezse bağlantı otomatik kopar
//! (`Not connected`).
//!
//! Bağlantı koparsa 1, 2, 4, 8, 15, 15… sn üstel geri çekilme; kod değişmez.
//!
//! TLS: Windows'ta `native-tls` = **SChannel** (OpenSSL yok, C derleyicisi yok).

use std::io;
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{connect, Message, WebSocket};

use crate::auth;
use crate::code;
use crate::config;
use crate::sensors;
use crate::ui;

/// Varsayılan röle ucu (PROTOCOL §1).
/// Birincil uc. `alperpamuk.me` bazi ISS'lerde SNI/DPI ile bloklaniyor
/// (telefondan acilmiyordu); `pamuk.tech` bloklanmiyor.
pub const DEFAULT_RELAY_URL: &str = "wss://sysdash.pamuk.tech/ws";

/// Yedek röle uçları. Özel alan adı (DNS/SSL) çöktüğünde uygulama bağlanamıyordu;
/// varsayılan uç kullanılıyorsa sırayla yedekler denenir. Kullanıcı kendi ucunu
/// (`SYSDASH_RELAY_URL` / config) verdiyse yedek denenmez.
const FALLBACK_RELAY_URLS: &[&str] = &[
    "wss://sysdash.alperpamuk.me/ws",
    "wss://sysdash-remote.taharamazan9.workers.dev/ws",
];

/// Denenecek uç listesi: birincil + (varsayılandaysa) yedekler.
fn relay_candidates() -> Vec<String> {
    let primary = relay_url();
    let mut v = vec![primary.clone()];
    if primary == DEFAULT_RELAY_URL {
        v.extend(FALLBACK_RELAY_URLS.iter().map(|s| s.to_string()));
    }
    v
}

/// Üstel geri çekilme basamakları (sn): 1, 2, 4, 8, 15, 15…
/// Yeniden bağlanma beklemesi. Kısa tutulur: kopma sonrası viewer 10-15 sn
/// boşta kalmasın (Cloudflare uzun WebSocket'leri ara ara kesiyor).
const BACKOFF_SECS: [u64; 5] = [1, 1, 2, 3, 5];

/// Okuma yoklama aralığı: 1 Hz döngüyü bloklamadan gelen mesajları toplar.
/// Okuma yoklamasi. 50 ms -> 250 ms: dongu saniyede 20 kez uyanip `ws.read()`
/// zaman asimina giriyordu ve CPU'nun buyuk kismi buydu. 250 ms'de saniyede 4
/// uyanma olur; kare 3 sn'de bir gonderildigi icin gecikme fark edilmez.
const READ_POLL: Duration = Duration::from_millis(250);

/// PROTOCOL §2: nonce 60 sn sonra geçersiz.
const NONCE_TTL: Duration = Duration::from_secs(60);

/// Kare aralığı (PROTOCOL §3: saniyede bir).
/// Kare araligi. 1 sn -> 3 sn: olcum gosterdi ki kare uretimi CPU'nun buyuk
/// kismi; 3 sn'de CPU ~1/3'e iner, trafik de ~1/3'e. Arayuz `ANIM_MS` ile
/// ayni surede yumusak gecis yapar, gozle fark edilmez.
const FRAME_INTERVAL: Duration = Duration::from_secs(3);

/// Viewer yokken bağlantının açık kalma süresi (kart: 2 dakika).
const IDLE_LIMIT: Duration = Duration::from_secs(120);

static START: OnceLock<Instant> = OnceLock::new();

/// Son viewer görülme anı (süreç başından itibaren ms).
static LAST_VIEWER_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// 2 dk sayacını sıfırlar: bağlantı kuruldu, viewer katıldı/ayrıldı.
fn touch_viewer() {
    LAST_VIEWER_MS.store(now_ms(), Ordering::Relaxed);
}

/// Viewer yokken 2 dk doldu mu?
fn idle_expired() -> bool {
    now_ms().saturating_sub(LAST_VIEWER_MS.load(Ordering::Relaxed))
        >= IDLE_LIMIT.as_millis() as u64
}

/// Şifre değişti sinyali: her `Save` bir artırır.
///
/// Ajan döngüsü her turda (50 ms okuma yoklaması) bu sayacı okur; değiştiyse
/// çalışan oturumu keser ve **aynı süreç içinde** yeni anahtarla yeniden bağlanır.
/// Böylece "şifre kaydedildi ama süreç eski anahtarı bellekte tutuyor" kusuru olmaz.
pub fn request_reconnect() {
    ui::bump_generation();
}

fn generation() -> u64 {
    ui::connect_generation()
}

/// `d` boyunca uyur; bağlantı kontrolü değişirse (Connect/Disconnect/şifre) erken
/// döner (`true`).
fn sleep_interruptible(d: Duration, gen: u64) -> bool {
    let deadline = Instant::now() + d;
    loop {
        if generation() != gen {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(100)));
    }
}

fn log(msg: &str) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    crate::log_line(&format!("[system-dashboard +{t:6.1}s] {msg}"));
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

/// Kareyi tel icin paketler: **1 bayt baslik + govde**.
///
/// - `0x01` → govde ham deflate (RFC 1951) ile sikistirilmis JSON
/// - `0x00` → govde duz JSON (sikistirma kazanc saglamazsa)
///
/// `permessage-deflate` kullanilmiyor: Cloudflare Worker'lari WebSocket
/// uzantisi anlasmiyor. Bu yuzden sikistirma uygulama katmaninda yapiliyor;
/// role govdeyi oldugu gibi iletir, viewer `DecompressionStream('deflate-raw')`
/// ile acar. Olcum: 717 B → ~330 B (%54).
fn pack_frame(json: &str) -> Vec<u8> {
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    let mut enc = DeflateEncoder::new(Vec::with_capacity(json.len() / 2), Compression::new(6));
    if enc.write_all(json.as_bytes()).is_ok() {
        if let Ok(out) = enc.finish() {
            // Baslik + govde duz JSON'dan kucukse sikistirilmis gonderilir.
            if out.len() + 1 < json.len() {
                let mut v = Vec::with_capacity(out.len() + 1);
                v.push(0x01);
                v.extend_from_slice(&out);
                return v;
            }
        }
    }
    let mut v = Vec::with_capacity(json.len() + 1);
    v.push(0x00);
    v.extend_from_slice(json.as_bytes());
    v
}

/// `base` + `?role=host&code=NNNNNN` (base'de zaten `?` varsa `&`).
fn endpoint(base: &str, code: &str) -> String {
    let sep = if base.contains('?') { '&' } else { '?' };
    format!("{base}{sep}role=host&code={code}")
}

/// Ajanın ana döngüsü: `Connect` bekle → bağlan → doğrula → 1 Hz kare.
///
/// `Connect` basılmadıkça **hiçbir ağ işlemi yapılmaz** (WS yok, ping yok).
/// Şifre henüz belirlenmemişse bağlanılmaz; kullanıcıya `Set a password first`
/// bildirilir ve istek kapatılır.
pub fn run() -> Result<(), String> {
    let code = code::code_cached().to_string();
    let mut sensors = sensors::Sensors::new();
    sensors.warm_up(Duration::from_millis(400));

    let mut attempt = 0usize;
    let mut url_idx = 0usize;
    let mut was_requested = false;
    // Sayac surec basinda sifirlanir: `Connect`'ten once gecen sure sayilmaz.
    touch_viewer();
    loop {
        let requested = ui::connect_requested();
        // Yeni `Connect` istegi: 2 dk sayaci bu andan baslar. Aksi halde uygulama
        // 2 dk bos bekledikten sonra basilan `Connect` aninda kopardi.
        if requested && !was_requested {
            touch_viewer();
        }
        was_requested = requested;

        // Bağlı değil: ağ trafiği yok.
        if !requested {
            ui::set_status(ui::Status::NotConnected);
            attempt = 0;
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }

        // 2 dk kuralı (bağlantı denemeleri arasında da işler).
        if ui::viewers() == 0 && idle_expired() {
            log("2 dk boyunca viewer gelmedi, bağlantı kesiliyor");
            ui::disconnect();
            continue;
        }

        let gen = ui::connect_generation();
        let key = match config::load_key() {
            Some(k) => k,
            None => {
                log("şifre yok: önce şifre kaydedilmeli");
                ui::toast("Set a password first");
                ui::disconnect();
                continue;
            }
        };

        let candidates = relay_candidates();
        let base = &candidates[url_idx % candidates.len()];
        let url = endpoint(base, &code);
        log(&format!("kod {code} · röle {url}"));
        ui::set_status(ui::Status::Connecting);

        match session(&url, &key, &mut sensors, gen) {
            // Oturum doğrulandıysa geri çekilmeyi sıfırla: kopma sonrası ilk
            // bekleme yine 1 sn olur (1, 2, 4, …).
            Ok(true) => attempt = 0,
            Ok(false) => {}
            Err(e) => {
                log(&format!("bağlantı hatası: {e}"));
                // Sonraki turda bir sonraki uç denenir (özel alan adı çökerse yedek).
                if candidates.len() > 1 {
                    url_idx = url_idx.wrapping_add(1);
                }
            }
        }

        // Oturum bitti: viewer sayacı sıfırlanır (durum satırına dokunmadan).
        ui::clear_viewers();
        // Kopma sonrasi sayac yenilenir: ajan hemen "2 dk doldu" deyip dusmesin.
        if ui::ever_had_viewer() {
            touch_viewer();
        }

        if !ui::connect_requested() {
            ui::set_status(ui::Status::NotConnected);
            continue;
        }
        if !ui::ever_had_viewer() && idle_expired() {
            log("2 dk boyunca viewer gelmedi, bağlantı kesiliyor");
            ui::disconnect();
            continue;
        }

        let wait = BACKOFF_SECS[attempt.min(BACKOFF_SECS.len() - 1)];
        attempt = (attempt + 1).min(BACKOFF_SECS.len() - 1);
        log(&format!("{wait} sn sonra yeniden bağlanılacak"));
        ui::set_status(ui::Status::Connecting);
        if sleep_interruptible(Duration::from_secs(wait), gen) {
            attempt = 0;
        }
    }
}

/// Tek bir bağlantı oturumu. Dönüş: oturum boyunca kimlik doğrulaması geçildi mi.
///
/// `gen` çağrı anındaki bağlantı nesli; değişirse (Disconnect / şifre) oturum kesilir.
fn session(
    url: &str,
    key: &[u8; 32],
    sensors: &mut sensors::Sensors,
    gen: u64,
) -> Result<bool, String> {
    let (mut ws, _resp) = connect(url).map_err(|e| format!("connect: {e}"))?;
    set_read_timeout(&ws, Some(READ_POLL)).map_err(|e| format!("read timeout: {e}"))?;
    log("bağlandı, kimlik doğrulaması bekleniyor");
    // Röleye bağlıyız ama henüz viewer yok: `Waiting for device…`.
    ui::set_status(ui::Status::Waiting);
    // 2 dk sayacı bağlantı anından başlar.
    touch_viewer();

    let mut nonces: Vec<(String, Instant)> = Vec::new();
    let mut authed = false;
    let mut ever_authed = false;
    let mut next_frame = Instant::now();
    // Bos baglanti: viewer yokken kare gitmedigi icin WebSocket bosta kaliyor ve
    // Cloudflare bir sure sonra kapatiyor ("Connection reset without closing
    // handshake"). 30 sn'de bir kucuk keepalive gonderilir.
    let mut next_keepalive = Instant::now() + Duration::from_secs(30);

    loop {
        // Kullanıcı `Disconnect` dedi ya da şifre değişti mi?
        if generation() != gen {
            log("bağlantı kontrolü değişti, oturum kesiliyor");
            return Ok(ever_authed);
        }
        // 2 dk kuralı: **hiç viewer gelmediyse** ve süre dolduysa kopar.
        // Bir kez viewer geldiyse (telefon uykuya dalıp düşse bile) bağlantı
        // bırakılmaz; kullanıcı `Disconnect` diyene kadar yeniden denenir.
        if !ui::ever_had_viewer() && idle_expired() {
            log("2 dk boyunca viewer gelmedi, oturum kesiliyor");
            ui::disconnect();
            return Ok(ever_authed);
        }

        // Bosta kalan baglanti icin keepalive (yalniz viewer yokken gerekli).
        if !authed && Instant::now() >= next_keepalive {
            let _ = ws.send(Message::text(r#"{"type":"keepalive"}"#));
            next_keepalive = Instant::now() + Duration::from_secs(30);
        }

        match ws.read() {
            Ok(Message::Text(text)) => {
                match handle_text(text.as_str(), &mut ws, key, &mut nonces)? {
                    Handled::Auth(true) => {
                        authed = true;
                        ever_authed = true;
                        next_frame = Instant::now();
                        // Kimlik dogrulandi = viewer var: 2 dk sayaci sifirlanir ve
                        // durum `Connected` olur. `viewer_joined` mesajina guvenmiyoruz
                        // (roleden gelmeyebiliyor); auth basarisi tek basina yeter.
                        touch_viewer();
                        ui::mark_viewer_seen();
                        ui::set_status(ui::Status::Connected);
                        log("viewer doğrulandı, kare akışı başlıyor");
                    }
                    Handled::Auth(false) => {
                        log("kimlik doğrulanamadı, kare gönderilmiyor");
                    }
                    // Son viewer gitti: kare üretimi/gönderimi durur. Röle zaten
                    // doğrulanmış viewer olmadığı için kareleri düşürüyordu; ajan
                    // boşuna CPU harcayıp upload ediyordu (ölçüldü: %2,3 CPU).
                    // Yeni viewer gelince `auth_need → auth_proof → auth_result`
                    // akışı `authed`'i yeniden `true` yapar, ek iş yok.
                    Handled::LastViewerLeft => {
                        if authed {
                            authed = false;
                            log("son viewer ayrıldı, kare akışı durdu");
                        }
                    }
                    Handled::Nothing => {}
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
            ws.send(Message::Binary(pack_frame(&frame).into()))
                .map_err(|e| format!("gönderim: {e}"))?;
            next_frame += FRAME_INTERVAL;
            let now = Instant::now();
            if next_frame < now {
                next_frame = now;
            }
        }
    }
}

/// `handle_text` sonucu: oturum döngüsünün tepki vermesi gereken olay.
enum Handled {
    /// İşlendi; oturum durumu değişmedi.
    Nothing,
    /// `auth_proof` işlendi: `true` = kimlik doğrulandı.
    Auth(bool),
    /// Son viewer ayrıldı: kare akışı durdurulmalı.
    LastViewerLeft,
}

/// Röleden gelen tek bir metin mesajını işler.
///
/// Dönüş: `Handled::Auth(ok)` yalnız `auth_proof` işlendiğinde (kimlik doğrulama
/// kararı); `Handled::LastViewerLeft` viewer sayısı sıfıra düştüğünde.
fn handle_text(
    raw: &str,
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    key: &[u8; 32],
    nonces: &mut Vec<(String, Instant)>,
) -> Result<Handled, String> {
    let msg: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(_) => return Ok(Handled::Nothing),
    };
    let kind = msg.get("type").and_then(Value::as_str).unwrap_or("");

    match kind {
        "auth_need" => {
            let nonce = auth::new_nonce()?;
            nonces.push((nonce.clone(), Instant::now()));
            send_json(ws, json!({ "type": "auth_challenge", "nonce": nonce }))?;
            log(&format!("auth_need → challenge {nonce}"));
            Ok(Handled::Nothing)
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
            Ok(Handled::Auth(ok))
        }
        "viewer_joined" => {
            // Durum satırı yalnız gerçek viewer varken `Connected` yazar.
            ui::add_viewer(1);
            touch_viewer();
            log(&format!("viewer katıldı (toplam {})", ui::viewers()));
            Ok(Handled::Nothing)
        }
        "viewer_left" => {
            ui::add_viewer(-1);
            // Son viewer ayrıldı: 2 dk sayacı buradan başlar.
            touch_viewer();
            let left = ui::viewers();
            log(&format!("viewer ayrıldı (toplam {left})"));
            // Sıfır viewer kaldıysa kare akışı durdurulur (bkz. `Handled`).
            Ok(if left == 0 {
                Handled::LastViewerLeft
            } else {
                Handled::Nothing
            })
        }
        "auth_failed" => {
            log("röle: auth_failed");
            Ok(Handled::Nothing)
        }
        "waiting" => {
            log("röle: waiting");
            Ok(Handled::Nothing)
        }
        other => {
            log(&format!("bilinmeyen mesaj tipi: {other:?}"));
            Ok(Handled::Nothing)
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

    #[test]
    fn idle_limit_is_two_minutes() {
        assert_eq!(IDLE_LIMIT, Duration::from_secs(120));
    }
}
