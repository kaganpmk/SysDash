//! Donanim parmak izi -> 6 haneli kod (PROTOCOL.md §6, harfiyen).
//!
//! ```text
//! fingerprint = MachineGuid | CPU ProcessorId | sistem diski seri no | BIOS UUID
//! h           = SHA-256(fingerprint)
//! code        = 100000 + (u64::from_be_bytes(h[0..8]) % 900000)
//! ```
//!
//! Okunamayan alan bos string olarak katilir; kod yine uretilir.

use std::ffi::c_void;

use sha2::{Digest, Sha256};
use windows::core::w;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

use crate::wmi;

/// HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid
fn machine_guid() -> Option<String> {
    unsafe {
        let sub = w!("SOFTWARE\\Microsoft\\Cryptography");
        let val = w!("MachineGuid");

        let mut size: u32 = 0;
        let rc = RegGetValueW(HKEY_LOCAL_MACHINE, sub, val, RRF_RT_REG_SZ, None, None, Some(&mut size));
        if rc != ERROR_SUCCESS || size == 0 {
            return None;
        }

        let mut buf = vec![0u8; size as usize];
        let rc = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            sub,
            val,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        );
        if rc != ERROR_SUCCESS {
            return None;
        }

        let units: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = String::from_utf16_lossy(&units);
        let s = s.trim_end_matches('\0').trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

/// WMI Win32_Processor.ProcessorId
fn cpu_processor_id() -> Option<String> {
    wmi::query_first("Win32_Processor", "ProcessorId")
}

/// WMI Win32_DiskDrive (Index=0).SerialNumber
fn system_disk_serial() -> Option<String> {
    let rows = wmi::query("Win32_DiskDrive", &["Index", "SerialNumber"]).ok()?;
    for row in rows {
        let index = row.first().cloned().flatten().unwrap_or_default();
        if index.trim() == "0" {
            return row.get(1).cloned().flatten();
        }
    }
    None
}

/// WMI Win32_ComputerSystemProduct.UUID
fn bios_uuid() -> Option<String> {
    wmi::query_first("Win32_ComputerSystemProduct", "UUID")
}

/// Dort bilesenin "|" ile birlesimi; okunamayan alan bos string.
pub fn fingerprint() -> String {
    let parts = [
        machine_guid().unwrap_or_default(),
        cpu_processor_id().unwrap_or_default(),
        system_disk_serial().unwrap_or_default(),
        bios_uuid().unwrap_or_default(),
    ];
    parts.join("|")
}

/// 6 hane, basinda 0 yok (100000..=999999).
pub fn code() -> String {
    let digest = Sha256::digest(fingerprint().as_bytes());
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[0..8]);
    let n = 100_000u64 + (u64::from_be_bytes(head) % 900_000);
    format!("{n:06}")
}

/// `code()` sonucunu surec omru boyunca onbellekler.
///
/// Kod donanima bagli ve sabit; WMI sorgulari (ProcessorId, disk seri no)
/// yuz milisaniyeler surdugu icin pencere/ajan dongusunde tekrar tekrar
/// hesaplanmaz.
pub fn code_cached() -> &'static str {
    static CACHE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CACHE.get_or_init(code)
}

/// Test/teshis icin: hangi bilesenler okunabildi.
#[allow(dead_code)] // yalniz testlerden cagrilir
pub fn components() -> [(&'static str, Option<String>); 4] {
    [
        ("MachineGuid", machine_guid()),
        ("ProcessorId", cpu_processor_id()),
        ("DiskSerial", system_disk_serial()),
        ("BiosUuid", bios_uuid()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_components_readable() {
        crate::wmi::init();
        let parts = components();
        for (name, value) in parts.iter() {
            println!("{name} = {value:?}");
        }
        // MachineGuid her Windows'ta okunabilir olmali.
        assert!(parts[0].1.is_some(), "MachineGuid okunamadi");
        // En az iki bilesen dolu olsun ki parmak izi gercekten donanima bagli olsun.
        let filled = parts.iter().filter(|(_, v)| v.is_some()).count();
        assert!(filled >= 2, "sadece {filled} bilesen okunabildi");
    }

    #[test]
    fn code_is_six_digits_and_stable() {
        crate::wmi::init();
        let a = code();
        let b = code();
        assert_eq!(a, b, "ayni makinede kod degismemeli");
        assert_eq!(a.len(), 6, "6 hane olmali: {a}");
        assert!(!a.starts_with('0'), "basinda 0 olmamali: {a}");
        let n: u64 = a.parse().expect("sayisal");
        assert!((100_000..=999_999).contains(&n), "aralik disi: {n}");
    }
}
