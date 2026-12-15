//! SysDash ajani — arka plan sureci, pencere/tepsi YOK.
//!
//! CLI (PROTOCOL.md §5):
//!   --code          6 haneli kodu yazar, cikar
//!   --once          tek kare JSON basar, cikar
//!   --set-password  konsoldan sifre alir, PBKDF2 -> DPAPI -> config
//!   --install       HKCU\...\Run altina SysDashAgent ekler
//!   --uninstall     ayni degeri siler
//!   (bayraksiz)     1 Hz kare dongusu (bu kartta stdout'a)
//!
//! Alt sistem `console`: CLI ciktisi cmd/PowerShell/bash hepsinde calisir. Dongu
//! modunda (bayraksiz) konsol penceresi hemen gizlenir — arka planda pencere gorunmez.

mod auth;
mod code;
mod config;
mod frame;
mod net;
mod sensors;
mod wmi;

use std::ffi::c_void;
use std::io::{self, Write};
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Console::{
    FreeConsole, GetConsoleMode, GetStdHandle, ReadConsoleW, SetConsoleMode, CONSOLE_MODE,
    ENABLE_ECHO_INPUT, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const RUN_KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: windows::core::PCWSTR = w!("SysDashAgent");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = args.first().map(|s| s.as_str()).unwrap_or("");

    // Dongu modu = arka plan: konsol penceresini gizle (oturum acilisinda gorunmesin).
    if args.is_empty() {
        detach_console();
    }

    wmi::init();

    let result = match flag {
        "--code" => cmd_code(),
        "--once" => cmd_once(),
        "--set-password" => cmd_set_password(),
        "--install" => cmd_install(),
        "--uninstall" => cmd_uninstall(),
        "--help" | "-h" | "/?" => {
            print_help();
            Ok(())
        }
        "" => net::run(),
        other => {
            eprintln!("bilinmeyen bayrak: {other}");
            print_help();
            std::process::exit(2);
        }
    };

    if let Err(e) = result {
        eprintln!("hata: {e}");
        std::process::exit(1);
    }
}

/// Dongu modunda konsolu tamamen birakir (arka plan sureci).
///
/// `ShowWindow(SW_HIDE)` yalniz pencereyi gizler; konsol nesnesi ve tamponlari
/// surecte kalir (olculdu: 21 MB -> 44 MB). `FreeConsole` konsolu birakir:
/// pencere acilmaz, bellek geri doner. Loglar bundan sonra dosyaya yazilir.
fn detach_console() {
    unsafe {
        let mut mode = CONSOLE_MODE(0);
        let is_console = match GetStdHandle(STD_OUTPUT_HANDLE) {
            Ok(h) => GetConsoleMode(h, &mut mode).is_ok(),
            Err(_) => false,
        };
        if !is_console {
            return;
        }
        let _ = FreeConsole();
    }
    open_log_file();
}

/// `%APPDATA%\SysDash\agent.log` — 512 KB'i asarsa sifirlanir.
fn open_log_file() {
    let dir = config::dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("agent.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 512 * 1024 {
            let _ = std::fs::remove_file(&path);
        }
    }
    if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = LOG.set(std::sync::Mutex::new(file));
    }
}

static LOG: std::sync::OnceLock<std::sync::Mutex<std::fs::File>> = std::sync::OnceLock::new();

/// Tek log yolu: konsol varsa stderr, yoksa dosya. `net.rs` de bunu kullanir.
pub fn log_line(msg: &str) {
    if let Some(file) = LOG.get() {
        if let Ok(mut f) = file.lock() {
            let _ = writeln!(f, "{msg}");
            let _ = f.flush();
            return;
        }
    }
    eprintln!("{msg}");
}

fn print_help() {
    println!("SysDash ajani");
    println!("  --code          6 haneli kodu yazar");
    println!("  --once          tek kare JSON basar");
    println!("  --set-password  sifre belirler (DPAPI ile saklanir)");
    println!("  --install       oturum acilisinda baslat");
    println!("  --uninstall     otomatik baslatmayi kaldir");
    println!("  (bayraksiz)     roleye baglan, 1 Hz kare gonder");
}

fn cmd_code() -> Result<(), String> {
    println!("{}", code::code());
    Ok(())
}

fn cmd_once() -> Result<(), String> {
    let mut s = sensors::Sensors::new();
    s.warm_up(Duration::from_millis(400));
    let f = s.frame();
    println!("{}", f.to_json());
    Ok(())
}

fn cmd_set_password() -> Result<(), String> {
    let code = code::code();
    let pw = read_password("SysDash sifresi: ")?;
    if pw.is_empty() {
        return Err("bos sifre kabul edilmiyor".to_string());
    }
    let again = read_password("Tekrar: ")?;
    if pw != again {
        return Err("sifreler eslesmiyor".to_string());
    }

    config::store_password(&pw, &code)?;
    println!("sifre kaydedildi (DPAPI, kullanici kapsami)");
    println!("kod: {code}");
    println!("dosya: {}", config::path().display());
    Ok(())
}

/// Konsoldan gizli giris. Konsol yoksa (boru hatti) satir okur.
fn read_password(prompt: &str) -> Result<String, String> {
    print!("{prompt}");
    let _ = io::stdout().flush();

    unsafe {
        let handle = match GetStdHandle(STD_INPUT_HANDLE) {
            Ok(h) => h,
            Err(_) => return read_line_plain(),
        };

        let mut mode = CONSOLE_MODE(0);
        if GetConsoleMode(handle, &mut mode).is_err() {
            return read_line_plain();
        }

        let old = mode;
        let _ = SetConsoleMode(handle, CONSOLE_MODE(mode.0 & !ENABLE_ECHO_INPUT.0));

        let mut buf = [0u16; 512];
        let mut read: u32 = 0;
        let res = ReadConsoleW(
            handle,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut read,
            None,
        );

        let _ = SetConsoleMode(handle, old);
        println!();

        res.map_err(|e| format!("ReadConsoleW: {e}"))?;
        let s = String::from_utf16_lossy(&buf[..read as usize]);
        Ok(s.trim_end_matches(['\r', '\n']).to_string())
    }
}

fn read_line_plain() -> Result<String, String> {
    let mut s = String::new();
    io::stdin()
        .read_line(&mut s)
        .map_err(|e| format!("stdin: {e}"))?;
    Ok(s.trim_end_matches(['\r', '\n']).to_string())
}

fn cmd_install() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let cmd = format!("\"{}\"", exe.display());

    unsafe {
        let mut key = HKEY::default();
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if rc != ERROR_SUCCESS {
            return Err(format!("RegCreateKeyExW: {}", rc.0));
        }

        let mut data: Vec<u8> = Vec::with_capacity((cmd.len() + 1) * 2);
        for unit in cmd.encode_utf16().chain(std::iter::once(0u16)) {
            data.extend_from_slice(&unit.to_le_bytes());
        }

        let rc = RegSetValueExW(key, RUN_VALUE, None, REG_SZ, Some(&data));
        let _ = RegCloseKey(key);
        if rc != ERROR_SUCCESS {
            return Err(format!("RegSetValueExW: {}", rc.0));
        }
    }

    println!("kuruldu: HKCU\\...\\Run\\SysDashAgent = {cmd}");
    Ok(())
}

fn cmd_uninstall() -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_SET_VALUE, &mut key);
        if rc != ERROR_SUCCESS {
            return Err(format!("RegOpenKeyExW: {}", rc.0));
        }

        let rc = RegDeleteValueW(key, RUN_VALUE);
        let _ = RegCloseKey(key);

        if rc == ERROR_FILE_NOT_FOUND {
            println!("zaten kurulu degil");
            return Ok(());
        }
        if rc != ERROR_SUCCESS {
            return Err(format!("RegDeleteValueW: {}", rc.0));
        }
    }

    println!("kaldirildi: HKCU\\...\\Run\\SysDashAgent");
    Ok(())
}
