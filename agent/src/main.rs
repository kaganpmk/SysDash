//! System Dashboard ajanı — **uygulama = pencere**.
//!
//! Pencere açıkken yaşar; `Connect` ile röleye bağlanır ve saniyede bir kare
//! gönderir; pencere kapanınca (`Close` veya X) süreç tamamen çıkar. Gizli arka
//! plan modu ve konsol ayırma (`FreeConsole`) yoktur.
//!
//! CLI (PROTOCOL.md §5):
//!   --code          6 haneli kodu yazar, çıkar
//!   --once          tek kare JSON basar, çıkar
//!   --set-password  konsoldan şifre alır, PBKDF2 -> DPAPI -> config
//!   --help          bu listeyi yazar
//!   (bayraksız)     pencere açılır; bağlantı `Connect` düğmesiyle kurulur
//!
//! Alt sistem `windows`: çift tıklamada konsol penceresi açılmaz. CLI bayrakları
//! için üst sürecin konsoluna bağlanılır (`AttachConsole`).

#![windows_subsystem = "windows"]

mod auth;
mod code;
mod config;
mod frame;
mod install;
mod net;
mod sensors;
mod ui;
mod wmi;

use std::ffi::c_void;
use std::io::{self, Write};
use std::time::Duration;

use windows::Win32::System::Console::{
    AttachConsole, GetConsoleMode, GetStdHandle, ReadConsoleW, SetConsoleMode, CONSOLE_MODE,
    ENABLE_ECHO_INPUT, ATTACH_PARENT_PROCESS, STD_INPUT_HANDLE,
};

fn main() {
    // `uninstall.exe` (bu exe'nin kopyası) kaldırma modunda çalışır.
    if install::is_uninstaller() {
        if let Err(e) = install::uninstall() {
            eprintln!("uninstall: {e}");
            std::process::exit(1);
        }
        return;
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = args.first().map(|s| s.as_str()).unwrap_or("");

    let result = match flag {
        "--code" => {
            attach_parent_console();
            cmd_code()
        }
        "--once" => {
            attach_parent_console();
            cmd_once()
        }
        "--set-password" => {
            attach_parent_console();
            cmd_set_password()
        }
        "--help" | "-h" | "/?" => {
            attach_parent_console();
            print_help();
            Ok(())
        }
        // `--settings` eski kısayollarla uyumluluk için: pencere zaten her zaman açılır.
        "" | "--settings" => run_app(),
        other => {
            attach_parent_console();
            eprintln!("unknown flag: {other}");
            print_help();
            std::process::exit(2);
        }
    };

    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/// CLI bayrakları için üst sürecin konsoluna bağlanır.
///
/// Alt sistem `windows` olduğu için çift tıklamada konsol yok; ama `cmd`/PowerShell'den
/// çalıştırıldığında çıktı görünmeli. Rust'in stdio tanıtıcıları ilk kullanımda
/// `GetStdHandle` ile alındığı için bu çağrı herhangi bir çıktıdan **önce** yapılır.
fn attach_parent_console() {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Uygulama modu: kurulum + tek örnek + ajan iş parçacığı + pencere.
///
/// Pencere kapanınca `ui::run` döner, `main` biter, süreç çıkar; ajan iş parçacığı
/// de süreçle birlikte olur (ayrı bir kapatma yolu yok).
fn run_app() -> Result<(), String> {
    wmi::init();
    open_log_file();

    // Kurulum: %LOCALAPPDATA%\Programs\SystemDashboard + uninstall.exe + Run kaydı.
    if let Err(e) = install::ensure() {
        log_line(&format!("kurulum: {e}"));
    }

    // Tek örnek: ikinci kopya çalışan pencereyi öne getirir ve çıkar.
    match ui::acquire_single_instance()? {
        ui::Instance::Second => {
            ui::signal_show();
            return Ok(());
        }
        ui::Instance::First => {}
    }

    // Ajan iş parçacığı: `Connect` bekler; bağlıyken 1 Hz kare.
    std::thread::spawn(|| {
        if let Err(e) = net::run() {
            log_line(&format!("ajan durdu: {e}"));
        }
    });

    ui::run()
}

/// `%APPDATA%\SystemDashboard\agent.log` — 512 KB'ı aşarsa sıfırlanır.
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

/// Tek log yolu: konsol varsa stderr, yoksa dosya. `net.rs` de bunu kullanır.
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
    println!("System Dashboard agent");
    println!("  --code          print the 6-digit connection code");
    println!("  --once          print one frame as JSON");
    println!("  --set-password  set the password (stored with DPAPI)");
    println!("  (no flag)       open the window");
}

fn cmd_code() -> Result<(), String> {
    // Kod donanım parmak izinden (WMI: ProcessorId, disk seri no, BIOS UUID)
    // türetilir; COM başlatılmadan bu sorgular boş döner ve **başka** bir kod
    // çıkar (ölçüldü: 822206 vs ajanın 930609). Ajan ile aynı kodu üretmek için
    // önce COM'i başlat.
    wmi::init();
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
    wmi::init();
    let code = code::code();
    let pw = read_password("System Dashboard password: ")?;
    if pw.is_empty() {
        return Err("empty password is not accepted".to_string());
    }
    let again = read_password("Repeat: ")?;
    if pw != again {
        return Err("passwords do not match".to_string());
    }

    config::store_password(&pw, &code)?;
    println!("password saved (DPAPI, user scope)");
    println!("code: {code}");
    println!("file: {}", config::path().display());
    Ok(())
}

/// Konsoldan gizli giriş. Konsol yoksa (boru hattı) satır okur.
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
