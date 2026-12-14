//! PROTOCOL.md §2 — challenge–response kimlik doğrulaması.
//!
//! Ajan (host) tek kullanımlık nonce üretir, viewer'ın `HMAC-SHA256(anahtar, nonce)`
//! proof'unu **sabit zamanlı** karşılaştırır. Şifre bu modülden hiç geçmez: yalnız
//! PBKDF2 ile türetilmiş 32 baytlık anahtar (`config::load_key`) kullanılır.
//!
//! Sözleşme ayrıntıları:
//! - `nonce` 32 hex karakter (16 bayt), her viewer için tek kullanımlık, 60 sn TTL.
//! - `proof` 64 hex karakter (32 bayt).
//! - HMAC'e nonce **ASCII hex metni** olarak verilir (hex bayta çözülmez).

use rand::rngs::SysRng;
use rand::TryRng;

use crate::config::hmac_sha256;

/// Nonce'un bayt uzunluğu (16 bayt → 32 hex karakter).
pub const NONCE_BYTES: usize = 16;
/// Nonce'un hex metin uzunluğu (PROTOCOL §2: `"<32 hex>"`).
pub const NONCE_HEX_LEN: usize = NONCE_BYTES * 2;
/// Proof'un hex metin uzunluğu (PROTOCOL §2: `"<64 hex>"`).
pub const PROOF_HEX_LEN: usize = 64;

/// 32 hex karakterlik tek kullanımlık nonce.
///
/// `OsRng` — rand 0.10'da bu tip `SysRng` adını aldı (aynı işletim sistemi
/// entropi kaynağı, `getrandom` üzerinden `BCryptGenRandom`).
pub fn new_nonce() -> Result<String, String> {
    let mut buf = [0u8; NONCE_BYTES];
    let mut rng = SysRng;
    rng.try_fill_bytes(&mut buf)
        .map_err(|e| format!("OsRng: {e}"))?;
    let hex = to_hex(&buf);
    debug_assert_eq!(hex.len(), NONCE_HEX_LEN);
    Ok(hex)
}

/// Kucuk harf hex.
pub fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Beklenen proof: `HMAC-SHA256(key, nonce.as_bytes())` → 64 hex.
pub fn expected_proof(key: &[u8; 32], nonce: &str) -> String {
    to_hex(&hmac_sha256(key, nonce.as_bytes()))
}

/// Gelen proof'u sabit zamanlı doğrular.
///
/// Uzunluk/alfabe kontrolü sabit zamanlı değildir (saldırganın zaten bildiği
/// bilgi); asıl karşılaştırma `ct_eq` ile yapılır.
pub fn verify_proof(key: &[u8; 32], nonce: &str, proof_hex: &str) -> bool {
    let got = proof_hex.trim().to_ascii_lowercase();
    if got.len() != PROOF_HEX_LEN || !got.bytes().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    let expected = expected_proof(key, nonce);
    ct_eq(expected.as_bytes(), got.as_bytes())
}

/// Sabit zamanlı bayt karşılaştırması (erken çıkış yok).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::derive_key;

    #[test]
    fn nonce_is_32_hex_and_unique() {
        let a = new_nonce().expect("OsRng");
        let b = new_nonce().expect("OsRng");
        assert_eq!(a.len(), NONCE_HEX_LEN, "nonce 32 hex olmali: {a}");
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()), "hex degil: {a}");
        assert_ne!(a, b, "iki nonce ayni olmamali");
    }

    #[test]
    fn hmac_known_vector_rfc4231_case2() {
        // RFC 4231 test case 2: key="Jefe", data="what do ya want for nothing?"
        let key = b"Jefe";
        let mac = hmac_sha256(key, b"what do ya want for nothing?");
        assert_eq!(
            to_hex(&mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn proof_matches_viewer_side() {
        // Viewer (Node) tarafi: key = PBKDF2(password, code, 100_000, 32),
        // proof = HMAC-SHA256(key, nonce).hex
        let key = derive_key("test1234", "123456");
        let nonce = "0123456789abcdef0123456789abcdef";
        let proof = expected_proof(&key, nonce);
        assert_eq!(proof.len(), PROOF_HEX_LEN);
        assert!(verify_proof(&key, nonce, &proof), "dogru proof reddedildi");
        assert!(
            verify_proof(&key, nonce, &proof.to_uppercase()),
            "buyuk harf hex kabul edilmeli"
        );
    }

    #[test]
    fn wrong_proof_rejected() {
        let key = derive_key("test1234", "123456");
        let nonce = "0123456789abcdef0123456789abcdef";
        let other = derive_key("yanlis-sifre", "123456");
        let bad = expected_proof(&other, nonce);
        assert!(!verify_proof(&key, nonce, &bad), "yanlis sifre kabul edildi");
        assert!(!verify_proof(&key, nonce, ""), "bos proof kabul edildi");
        assert!(!verify_proof(&key, nonce, "zz"), "gecersiz hex kabul edildi");
        // Ayni anahtar, farkli nonce -> gecersiz
        assert!(!verify_proof(&key, "ffffffffffffffffffffffffffffffff", &bad));
    }

    #[test]
    fn ct_eq_behaviour() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert!(ct_eq(b"", b""));
    }
}
