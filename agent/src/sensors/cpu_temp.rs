//! CPU sicakligi — WMI `Win32_PerfFormattedData_Counters_ThermalZoneInformation`.
//!
//! Birim tuzagi: sinifin `Temperature` alani dokumanda "Kelvin x 10" diye gecer ama
//! bu makinede duz Kelvin donuyor (337), `HighPrecisionTemperature` ise Kelvin x 10
//! (3372). Ikisi de denenip makul araliga (-20..150 °C) dusen yorum secilir.
//!
//! Birden fazla termal bolge varsa en yuksegi alinir. Sinif yoksa / deger okunamazsa
//! `None` doner — uydurma 0 YAZILMAZ. Yonetici hakki gerekmez.

use crate::wmi;

const CLASS: &str = "Win32_PerfFormattedData_Counters_ThermalZoneInformation";

pub fn read() -> Option<f64> {
    let rows = wmi::query(CLASS, &["HighPrecisionTemperature", "Temperature"]).ok()?;
    let mut best: Option<f64> = None;

    for row in rows {
        for cell in row.iter().flatten() {
            let Ok(raw) = cell.trim().parse::<f64>() else { continue };
            let Some(celsius) = to_celsius(raw) else { continue };
            best = Some(match best {
                Some(b) if b >= celsius => b,
                _ => celsius,
            });
        }
    }

    best.map(|c| (c * 10.0).round() / 10.0)
}

/// Ham degeri °C'ye cevirir; iki olasi birimi (Kelvin x 10, Kelvin) dener.
fn to_celsius(raw: f64) -> Option<f64> {
    if raw <= 0.0 {
        return None;
    }
    for cand in [raw / 10.0 - 273.15, raw - 273.15] {
        if (-20.0..150.0).contains(&cand) {
            return Some(cand);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_autodetect() {
        // Kelvin x 10 (yuksek hassasiyet alani)
        assert!((to_celsius(3372.0).unwrap() - 64.05).abs() < 0.01);
        // Duz Kelvin (Temperature alani)
        assert!((to_celsius(337.0).unwrap() - 63.85).abs() < 0.01);
        // Anlamsiz deger -> None
        assert!(to_celsius(0.0).is_none());
        assert!(to_celsius(5.0).is_none());
    }
}

