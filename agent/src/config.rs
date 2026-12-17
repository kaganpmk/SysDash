//! `%APPDATA%\SystemDashboard\config.json` — kod + DPAPI ile korunmus sifre anahtari.
//!
//! Sifre hicbir zaman duz metin olarak diske yazilmaz: PBKDF2-SHA256 ile turetilen
//! 32 baytlik anahtar CryptProtectData (DPAPI, kullanici kapsami) ile sifrelenir.
//! Yalnizca sifrenin **uzunlugu** (`password_len`) saklanir; arayuz kayittan sonra
//! alanda o kadar nokta gosterebilsin diye (sifrenin kendisi degil).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use windows::core::PCWSTR;
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
};
use windows::Win32::System::Com::CoTaskMemFree;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    /// 6 haneli kod (bilgi amacli; her calistirmada yeniden turetilir)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// DPAPI blob'unun base64 hali (PBKDF2 ciktisi, 32 bayt)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_blob: Option<String>,
    /// Unix saniye
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_set_at: Option<u64>,
    /// Sifrenin karakter sayisi (sifre degil; arayuzde nokta sayisi icin).
    #[serde(
        default,
        rename = "passwordLen",
        skip_serializing_if = "Option::is_none"
    )]
    pub password_len: Option<usize>,
    /// Röle ucu (ortam `SYSDASH_RELAY_URL` > bu alan > varsayılan).
    #[serde(
        default,
        rename = "relayUrl",
        skip_serializing_if = "Option::is_none"
    )]
    pub relay_url: Option<String>,
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("SystemDashboard")
}

pub fn path() -> PathBuf {
    dir().join("config.json")
}

pub fn load() -> Config {
    let p = path();
    match fs::read_to_string(&p) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => Config::default(),
    }
}

pub fn save(cfg: &Config) -> Result<(), String> {
    let d = dir();
    fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let p = path();
    fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))
}

/// PBKDF2-HMAC-SHA256(password, salt = code, 100_000 tur, 32 bayt).
pub fn derive_key(password: &str, salt: &str) -> [u8; 32] {
    let dk = pbkdf2_sha256(password.as_bytes(), salt.as_bytes(), 100_000, 32);
    let mut key = [0u8; 32];
    key.copy_from_slice(&dk[..32]);
    key
}

pub(crate) fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        let d = Sha256::digest(key);
        k[..32].copy_from_slice(&d);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner);
    let out = outer.finalize();

    let mut r = [0u8; 32];
    r.copy_from_slice(&out);
    r
}

fn pbkdf2_sha256(password: &[u8], salt: &[u8], iters: u32, dklen: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(dklen);
    let mut block: u32 = 1;
    while out.len() < dklen {
        let mut msg = Vec::with_capacity(salt.len() + 4);
        msg.extend_from_slice(salt);
        msg.extend_from_slice(&block.to_be_bytes());

        let mut u = hmac_sha256(password, &msg);
        let mut t = u;
        for _ in 1..iters {
            u = hmac_sha256(password, &u);
            for i in 0..32 {
                t[i] ^= u[i];
            }
        }
        out.extend_from_slice(&t);
        block += 1;
    }
    out.truncate(dklen);
    out
}

/// DPAPI (kullanici kapsami) ile sifreler.
pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(
            &input,
            PCWSTR::null(),
            None,
            None,
            None,
            0,
            &mut out,
        )
        .map_err(|e| format!("CryptProtectData: {e}"))?;

        let blob = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        CoTaskMemFree(Some(out.pbData as *const std::ffi::c_void));
        Ok(blob)
    }
}

/// DPAPI blob'unu cozer.
#[allow(dead_code)] // WebSocket/auth karti kullanacak
pub fn unprotect(blob: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: blob.len() as u32,
            pbData: blob.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, None, None, None, 0, &mut out)
            .map_err(|e| format!("CryptUnprotectData: {e}"))?;

        let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        CoTaskMemFree(Some(out.pbData as *const std::ffi::c_void));
        Ok(data)
    }
}

/// Sifreyi turetir, DPAPI ile sifreleyip config'e yazar.
pub fn store_password(password: &str, code: &str) -> Result<(), String> {
    let key = derive_key(password, code);
    let blob = protect(&key)?;
    let mut cfg = load();
    cfg.code = Some(code.to_string());
    cfg.password_blob = Some(b64_encode(&blob));
    cfg.password_set_at = Some(now_unix());
    cfg.password_len = Some(password.chars().count());
    save(&cfg)
}

/// Kayitli sifrenin karakter sayisi (arayuzde nokta sayisi icin).
#[allow(dead_code)] // arayuz sifreyi alanda tuttugu icin su an cagrilmiyor
pub fn password_len() -> Option<usize> {
    load().password_len
}

/// Config'teki anahtari cozer (yoksa `None`).
#[allow(dead_code)] // WebSocket/auth karti kullanacak
pub fn load_key() -> Option<[u8; 32]> {
    let cfg = load();
    let blob = b64_decode(cfg.password_blob.as_deref()?)?;
    let raw = unprotect(&blob).ok()?;
    if raw.len() != 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&raw);
    Some(key)
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub fn b64_decode(text: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::with_capacity(text.len());
    for c in text.bytes() {
        match c {
            b'A'..=b'Z' => vals.push(c - b'A'),
            b'a'..=b'z' => vals.push(c - b'a' + 26),
            b'0'..=b'9' => vals.push(c - b'0' + 52),
            b'+' => vals.push(62),
            b'/' => vals.push(63),
            b'=' | b'\r' | b'\n' | b' ' => {}
            _ => return None,
        }
    }
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3);
    for chunk in vals.chunks(4) {
        let mut n: u32 = 0;
        for (i, v) in chunk.iter().enumerate() {
            n |= (*v as u32) << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64_roundtrip() {
        for len in 0..40usize {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 % 256) as u8).collect();
            let enc = b64_encode(&data);
            assert_eq!(b64_decode(&enc).unwrap(), data, "len={len}");
        }
    }

    #[test]
    fn pbkdf2_known_vector() {
        // RFC 6070 benzeri: PBKDF2-HMAC-SHA256("password","salt",1,32)
        let dk = pbkdf2_sha256(b"password", b"salt", 1, 32);
        let hex: String = dk.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
    }

    #[test]
    fn dpapi_roundtrip() {
        let key = derive_key("test-sifre", "123456");
        let blob = protect(&key).expect("CryptProtectData");
        assert_ne!(blob.as_slice(), key.as_slice(), "blob duz metin olmamali");
        let back = unprotect(&blob).expect("CryptUnprotectData");
        assert_eq!(back, key.to_vec());
    }
}
