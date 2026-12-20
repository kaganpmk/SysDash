//! Kurulum / kaldırma.
//!
//! - Kurulum yeri: **`%LOCALAPPDATA%\Programs\SystemDashboard\`** (tek yer).
//! - İlk çalıştırmada exe kendini oraya kopyalar (zaten oradaysa atlar),
//!   `uninstall.exe` yazar ve Windows açılışında otomatik başlatma kaydını kurar
//!   (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\SystemDashboard`).
//! - `uninstall.exe` bu exe'nin kopyasıdır: dosya adı `uninstall.exe` ise süreç
//!   kaldırma modunda çalışır — çalışan uygulamayı durdurur, Run kaydını siler,
//!   `%APPDATA%\SystemDashboard\` ayar klasörünü ve kurulum klasörünü siler
//!   (kendini silen basit bir `.bat` üreteci ile).

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
};

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("SystemDashboard");

const EXE_NAME: &str = "SystemDashboard.exe";
const UNINSTALL_NAME: &str = "uninstall.exe";

/// `%LOCALAPPDATA%\Programs\SystemDashboard`
pub fn install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Programs").join("SystemDashboard")
}

/// Kurulum Inno Setup ile mi yapıldı? (yaninda `unins000.exe` varsa evet)
pub fn is_managed_install() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("unins000.exe").is_file()))
        .unwrap_or(false)
}

/// Bu süreç `uninstall.exe` olarak mı çalışıyor?
pub fn is_uninstaller() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        .map(|n| n == UNINSTALL_NAME)
        .unwrap_or(false)
}

/// Kurulumu tamamlar: exe + `uninstall.exe` + otomatik başlatma kaydı.
///
/// Zaten kurulum klasöründen çalışıyorsa kopyalama atlanır. Kopyalama hatası
/// (ör. hedef exe başka bir örnek tarafından kilitli) uygulamayı durdurmaz;
/// yalnız loga yazılır.
pub fn ensure() -> Result<(), String> {
    // Inno Setup ile kurulduysa (yaninda `unins000.exe` var) kopyalama ve
    // otomatik baslatma kaydi kurulumun isi; uygulama kendini kurmaz.
    if is_managed_install() {
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let dir = install_dir();
    let target = dir.join(EXE_NAME);

    let in_place = exe.parent().map(|p| same_path(p, &dir)).unwrap_or(false);

    if !in_place {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if let Err(e) = std::fs::copy(&exe, &target) {
            crate::log_line(&format!("kurulum: exe kopyalanamadı: {e}"));
        }
    }

    let uninstaller = dir.join(UNINSTALL_NAME);
    if !uninstaller.is_file() {
        if let Err(e) = std::fs::copy(&exe, &uninstaller) {
            crate::log_line(&format!("kurulum: uninstall.exe yazılamadı: {e}"));
        }
    }

    set_run_key(&target)?;
    Ok(())
}

/// Kaldırma: süreç durdur, Run kaydı sil, ayar + kurulum klasörlerini sil.
pub fn uninstall() -> Result<(), String> {
    // 1) Çalışan uygulamayı durdur. Süreç adı `uninstall.exe` olduğu için
    //    bu çağrı kendisini öldürmez.
    let _ = Command::new("taskkill")
        .args(["/IM", EXE_NAME, "/F"])
        .output();

    // 2) Otomatik başlatma kaydı.
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_SUBKEY, RUN_VALUE);
    }

    // 3) Ayar klasörü (%APPDATA%\SystemDashboard).
    let cfg = crate::config::dir();
    if cfg.exists() {
        let _ = std::fs::remove_dir_all(&cfg);
    }

    // 4) Kurulum klasörü: kendi exe'si çalıştığı için doğrudan silinemez;
    //    kendini silen bir .bat üretilir.
    let dir = install_dir();
    let bat = std::env::temp_dir().join("systemdashboard-uninstall.bat");
    let script = format!(
        "@echo off\r\ntimeout /t 2 /nobreak >nul\r\nrmdir /s /q \"{}\"\r\ndel /f /q \"%~f0\"\r\n",
        dir.display()
    );
    std::fs::write(&bat, script).map_err(|e| format!("{}: {e}", bat.display()))?;
    Command::new("cmd")
        .args(["/C", "start", "/min", "", &bat.to_string_lossy()])
        .spawn()
        .map_err(|e| format!("cmd: {e}"))?;
    Ok(())
}

/// `HKCU\...\Run\SystemDashboard` = `"<kurulum>\SystemDashboard.exe"`.
fn set_run_key(exe: &Path) -> Result<(), String> {
    let value = format!("\"{}\"", exe.display());
    let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0u16)).collect();
    unsafe {
        let rc = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            RUN_VALUE,
            REG_SZ.0,
            Some(wide.as_ptr() as *const c_void),
            (wide.len() * 2) as u32,
        );
        if rc != ERROR_SUCCESS {
            return Err(format!("RegSetKeyValueW: {}", rc.0));
        }
    }
    Ok(())
}

/// Windows yolları büyük/küçük harf duyarsız; ayraçları da eşitle.
fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}
