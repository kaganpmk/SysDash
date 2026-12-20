//! System Dashboard penceresi — Win32, harici UI kutuphanesi yok.
//!
//! **Pencere = uygulamanin tamami.** Acilista gorunur; otomatik baglanma **yoktur**:
//! role baglanti yalniz `Connect` dugmesiyle kurulur.
//!
//! **Tepsi / arka plan:** bagliyken X (ve `Close`) pencereyi gizler; surec calismaya
//! ve kare gondermeye devam eder, tepsi ikonu gorunur. Bagli degilken X sureci bitirir.
//! Tepsi: sol tik -> pencereyi goster; sag tik -> `Open` / `Disconnect` / `Quit`.
//! Ikon **yalniz pencere gizliyken** eklenir (gorunurken tepsi kalabaligi yok).
//!
//! Akis:
//! ```text
//! ana is parcacigi  : Win32 mesaj dongusu (bu modul)
//! ajan is parcacigi : net::run() — Connect bekler, bagliyken 1 Hz kare
//! ikinci kopya      : mutex'i gorur -> adlandirilmis olayi set eder -> cikar
//! ```
//!
//! Durum satiri yalnizca **gercek viewer** varken `Connected` yazar; role bagli
//! olmak yetmez (viewer sayisi >= 1 sarti; `net.rs` `viewer_joined`/`viewer_left`
//! mesajlarindan sayar).
//!
//! Gorsel dil Tezgah paleti: zemin #0D0F14, kart #161A21, sinir #2A2F38,
//! aksan #A9F1FE, ikincil metin #7C8798, ana metin #F1F5F9.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT,
    RECT, SIZE, WAIT_EVENT, WAIT_FAILED, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, Ellipse, EndPaint, FillRect, GetDC, GetPixel,
    GetStockObject, GetTextExtentPoint32W, InvalidateRect, Rectangle, ReleaseDC, RoundRect,
    SelectObject,
    SetBkColor, SetBkMode, SetTextColor, TextOutW, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, FF_DONTCARE, FW_BOLD, FW_SEMIBOLD, HDC, HFONT, NULL_BRUSH,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT, VARIABLE_PITCH,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, ResetEvent, SetEvent, EVENT_MODIFY_STATE,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, SetWindowSubclass, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD,
    NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetClientRect,
    GetCursorPos, GetDlgItem, GetSystemMetrics, GetWindowTextW, IsIconic, IsWindowVisible,
    LoadCursorW, LoadImageW, MsgWaitForMultipleObjects, PeekMessageW, PostMessageW, PostQuitMessage,
    RegisterClassW, SendMessageW, SetCursor, SetForegroundWindow, SetTimer, ShowWindow,
    SetWindowTextW, TrackPopupMenu, TranslateMessage, ASFW_ANY, CS_HREDRAW, CS_VREDRAW,
    ES_AUTOHSCROLL, ES_PASSWORD,
    HICON, HMENU, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MF_SEPARATOR, MF_STRING, MSG,
    PM_REMOVE, QS_ALLINPUT, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CTLCOLOREDIT, WM_DESTROY,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NULL, WM_PAINT, WM_QUIT,
    WM_RBUTTONUP, WM_SETFONT, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CHILD,
    WS_EX_APPWINDOW, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};

use crate::code;
use crate::config;
use crate::net;

/// Ikinci kopya: "pencereyi goster" (`WM_APP + 2`; `WM_APP + 1` tepsiye ayrildi).
pub const WM_SHOW_SETTINGS: u32 = WM_APP + 2;
/// Tepsi ikonunun geri cagri mesaji (`Shell_NotifyIconW` -> `uCallbackMessage`).
const WM_TRAYICON: u32 = WM_APP + 1;

/// `WM_MOUSELEAVE` (UI::Controls'ta tanimli; fazladan feature acmamak icin burada).
const WM_MOUSELEAVE: u32 = 0x02A3;
/// `WM_PRINTCLIENT` — PrintWindow / ekran goruntusu icin.
const WM_PRINTCLIENT: u32 = 0x0318;
/// `EM_SETPASSWORDCHAR` — 0 verilirse maskeleme kalkar (`Show` dugmesi).
const EM_SETPASSWORDCHAR: u32 = 0x00CC;
/// Maskeli alanda gosterilen karakter: `•` (U+25CF).
const PASSWORD_CHAR: usize = 0x25CF;

const CLASS_NAME: PCWSTR = w!("SystemDashboardWindow");
const WINDOW_TITLE: PCWSTR = w!("System Dashboard");
const MUTEX_GLOBAL: PCWSTR = w!("Global\\SystemDashboard_SingleInstance_v1");
const MUTEX_LOCAL: PCWSTR = w!("Local\\SystemDashboard_SingleInstance_v1");
const EVENT_NAME: PCWSTR = w!("Local\\SystemDashboard_ShowWindow_v1");

const ID_EDIT: i32 = 101;
const TIMER_ID: usize = 1;

/// Tepsi ikonunun kimligi (`NOTIFYICONDATAW.uID`).
const TRAY_UID: u32 = 1;
/// Tepsi menusu komut kimlikleri (`TrackPopupMenu` + `TPM_RETURNCMD`).
const ID_TRAY_OPEN: i32 = 1;
const ID_TRAY_DISCONNECT: i32 = 2;
const ID_TRAY_QUIT: i32 = 3;

// --- Tezgah paleti ---------------------------------------------------------
const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}
const C_BG: COLORREF = rgb(0x0D, 0x0F, 0x14);
const C_CARD: COLORREF = rgb(0x16, 0x1A, 0x21);
const C_BORDER: COLORREF = rgb(0x2A, 0x2F, 0x38);
const C_ACCENT: COLORREF = rgb(0xA9, 0xF1, 0xFE);
const C_MUTED: COLORREF = rgb(0x7C, 0x87, 0x98);
const C_TEXT: COLORREF = rgb(0xF1, 0xF5, 0xF9);
const C_HOVER: COLORREF = rgb(0x1E, 0x24, 0x2D);

// --- durum ----------------------------------------------------------------
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    /// Kullanici `Connect` demedi (acilistaki durum).
    NotConnected = 0,
    /// Role baglantisi kuruluyor / yeniden deneniyor.
    Connecting = 1,
    /// Role bagli ve dogrulama tamam, ama **viewer yok**.
    Waiting = 2,
    /// En az bir viewer bagli.
    Connected = 3,
}

static STATUS: AtomicU8 = AtomicU8::new(Status::NotConnected as u8);

/// Kullanici `Connect` dedi mi? (ajan is parcacigi bunu bekler)
static CONNECT_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Baglanti kontrol nesli: Connect / Disconnect / sifre degisimi her turda artar.
static CONNECT_GEN: AtomicU64 = AtomicU64::new(0);
/// Dogrulanmis viewer sayisi (`viewer_joined` / `viewer_left`).
static VIEWERS: AtomicU32 = AtomicU32::new(0);
/// `Show` dugmesi basili mi (sifre duz metin).
static SHOW_HELD: AtomicBool = AtomicBool::new(false);

pub fn set_status(s: Status) {
    STATUS.store(s as u8, Ordering::Relaxed);
}

pub fn status() -> Status {
    match STATUS.load(Ordering::Relaxed) {
        3 => Status::Connected,
        2 => Status::Waiting,
        1 => Status::Connecting,
        _ => Status::NotConnected,
    }
}

pub fn connect_requested() -> bool {
    CONNECT_REQUESTED.load(Ordering::Relaxed)
}

pub fn connect_generation() -> u64 {
    CONNECT_GEN.load(Ordering::Relaxed)
}

/// Bağlantı kontrol neslini artırır (şifre değişti: oturum kesilip yeniden kurulur).
pub fn bump_generation() {
    CONNECT_GEN.fetch_add(1, Ordering::Relaxed);
}

/// Viewer sayacını sıfırlar; durum satırına dokunmaz (oturum sonu).
pub fn clear_viewers() {
    VIEWERS.store(0, Ordering::Relaxed);
}

/// `Connect`: role baglanma istegini acar.
pub fn request_connect() {
    CONNECT_REQUESTED.store(true, Ordering::Relaxed);
    CONNECT_GEN.fetch_add(1, Ordering::Relaxed);
    set_status(Status::Connecting);
}

/// `Disconnect` (veya 2 dk kurali): istegi kapatir, durumu `Not connected` yapar.
pub fn disconnect() {
    CONNECT_REQUESTED.store(false, Ordering::Relaxed);
    VIEWERS.store(0, Ordering::Relaxed);
    set_status(Status::NotConnected);
    CONNECT_GEN.fetch_add(1, Ordering::Relaxed);
}

pub fn viewers() -> u32 {
    VIEWERS.load(Ordering::Relaxed)
}

/// Viewer sayacini gunceller ve durum satirini turetir.
pub fn add_viewer(delta: i32) {
    let cur = VIEWERS.load(Ordering::Relaxed) as i32;
    let next = (cur + delta).max(0) as u32;
    VIEWERS.store(next, Ordering::Relaxed);
    if next >= 1 {
        set_status(Status::Connected);
    } else if connect_requested() {
        set_status(Status::Waiting);
    } else {
        set_status(Status::NotConnected);
    }
}

// --- pencere durumu -------------------------------------------------------
static HWND_MAIN: AtomicIsize = AtomicIsize::new(0);
static EDIT_HWND: AtomicIsize = AtomicIsize::new(0);
/// Sifre alaninda **yer tutucu noktalar** mi var? Kayitli sifre varsa alan bos
/// gorunmesin diye uzunluk kadar `•` yazilir; kullanici alana dokununca silinir.
static PLACEHOLDER: AtomicBool = AtomicBool::new(false);
static MUTEX_HANDLE: AtomicIsize = AtomicIsize::new(0);
static EVENT_HANDLE: AtomicIsize = AtomicIsize::new(0);
/// Tepsi ikonu su an eklendi mi? (yalniz pencere gizliyken `true`)
static TRAY_ADDED: AtomicBool = AtomicBool::new(false);
/// Exe'ye gomulu ikon (`LoadImageW`, kaynak kimligi 1) — tepsi de bunu kullanir.
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static SCALE_BITS: AtomicU32 = AtomicU32::new(0);
static HOVER: AtomicU8 = AtomicU8::new(0);
static LAST_KEY: AtomicU32 = AtomicU32::new(u32::MAX);

static FONT_LABEL: AtomicIsize = AtomicIsize::new(0);
static FONT_DIGITS: AtomicIsize = AtomicIsize::new(0);
static FONT_BODY: AtomicIsize = AtomicIsize::new(0);
static FONT_BUTTON: AtomicIsize = AtomicIsize::new(0);
static FONT_STATUS: AtomicIsize = AtomicIsize::new(0);
static BRUSH_FIELD: AtomicIsize = AtomicIsize::new(0);

static CODE: OnceLock<String> = OnceLock::new();
static TOAST: Mutex<Option<(String, Instant)>> = Mutex::new(None);

const H_NONE: u8 = 0;
const H_COPY: u8 = 1;
const H_SAVE: u8 = 2;
const H_CLOSE: u8 = 3;
const H_SHOW: u8 = 4;
const H_CONNECT: u8 = 5;

fn scale() -> f32 {
    let bits = SCALE_BITS.load(Ordering::Relaxed);
    if bits == 0 {
        1.0
    } else {
        f32::from_bits(bits)
    }
}

fn px(v: f32, s: f32) -> i32 {
    (v * s).round() as i32
}

fn code_str() -> &'static str {
    CODE.get_or_init(|| code::code_cached().to_string())
}

fn hwnd_main() -> Option<HWND> {
    let v = HWND_MAIN.load(Ordering::Relaxed);
    if v == 0 {
        None
    } else {
        Some(HWND(v as *mut c_void))
    }
}

fn font(slot: &AtomicIsize) -> HFONT {
    HFONT(slot.load(Ordering::Relaxed) as *mut c_void)
}

// --- yerlesim (mantiksal px, 420x300 taban) -------------------------------
#[derive(Clone, Copy)]
struct Layout {
    card_code: RECT,
    card_pass: RECT,
    copy_btn: RECT,
    show_btn: RECT,
    save_btn: RECT,
    connect_btn: RECT,
    close_btn: RECT,
    edit_frame: RECT,
    scale: f32,
}

fn layout() -> Layout {
    let s = scale();
    let r = |l: f32, t: f32, rr: f32, b: f32| RECT {
        left: px(l, s),
        top: px(t, s),
        right: px(rr, s),
        bottom: px(b, s),
    };
    Layout {
        card_code: r(18.0, 18.0, 402.0, 126.0),
        card_pass: r(18.0, 136.0, 402.0, 216.0),
        copy_btn: r(306.0, 46.0, 386.0, 76.0),
        // Goz ikonu ayri dugme degil: sifre alaninin ICINDE, sag kenarda (standart).
        edit_frame: r(34.0, 164.0, 300.0, 192.0),
        show_btn: r(264.0, 164.0, 298.0, 192.0),
        save_btn: r(308.0, 164.0, 386.0, 192.0),
        connect_btn: r(196.0, 244.0, 306.0, 272.0),
        close_btn: r(316.0, 244.0, 386.0, 272.0),
        scale: s,
    }
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn point(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

// --- tek ornek ------------------------------------------------------------
pub enum Instance {
    First,
    Second,
}

/// Adlandirilmis olayi ve mutex'i kurar.
///
/// `Global\` nesneleri `SeCreateGlobalPrivilege` ister; standart kullanici
/// hesabinda olusmazsa `Local\` ad alanina dusulur (ayni oturum icinde tek
/// ornek yeterli).
pub fn acquire_single_instance() -> Result<Instance, String> {
    unsafe {
        // Olay once kurulur: ikinci kopya mutex'i gordugunde sinyal birakabilecek.
        let ev = CreateEventW(None, false, false, EVENT_NAME)
            .map_err(|e| format!("CreateEventW: {e}"))?;
        EVENT_HANDLE.store(ev.0 as isize, Ordering::Relaxed);

        let handle = match CreateMutexW(None, false, MUTEX_GLOBAL) {
            Ok(h) => h,
            Err(_) => CreateMutexW(None, false, MUTEX_LOCAL)
                .map_err(|e| format!("CreateMutexW: {e}"))?,
        };
        let already = GetLastError() == ERROR_ALREADY_EXISTS;

        if already {
            let _ = CloseHandle(handle);
            return Ok(Instance::Second);
        }

        MUTEX_HANDLE.store(handle.0 as isize, Ordering::Relaxed);
        Ok(Instance::First)
    }
}

/// Calisan ajana "pencereyi goster" der.
pub fn signal_show() {
    unsafe {
        // Ikinci kopya kullanici tarafindan baslatildigi icin on plan hakki vardir;
        // bu hakki calisan surece devret, yoksa `SetForegroundWindow` sessizce
        // reddedilir (pencere yalniz simgeden geri yuklenir, one gelmez).
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        for _ in 0..20 {
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, EVENT_NAME) {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Ok(hwnd) = FindWindowW(CLASS_NAME, PCWSTR::null()) {
            let _ = PostMessageW(Some(hwnd), WM_SHOW_SETTINGS, WPARAM(0), LPARAM(0));
        }
    }
}

// --- giris ----------------------------------------------------------------
/// Pencereyi olusturur ve mesaj dongusunu calistirir (bloklar).
///
/// Donus = pencere kapatildi; cagiran (`main`) sureci bitirir.
pub fn run() -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let s = (GetDpiForSystem() as f32 / 96.0).max(1.0);
        SCALE_BITS.store(s.to_bits(), Ordering::Relaxed);

        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let cursor = LoadCursorW(None, IDC_ARROW).map_err(|e| format!("LoadCursorW: {e}"))?;

        // Pencere ikonu: exe'ye gomulu ikon (kaynak kimligi 1). Sinif ikonu olmadan
        // baslik cubugunda ve Alt+Tab'da varsayilan bos ikon gorunuyordu.
        let icon = LoadImageW(
            Some(hinst.into()),
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        )
        .ok();
        // Tepsi ikonu da ayni gomulu ikonu kullanir (kaynak kimligi 1).
        TRAY_ICON.store(icon.map(|h| h.0 as isize).unwrap_or(0), Ordering::Relaxed);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: cursor,
            hIcon: icon.map(|h| HICON(h.0 as *mut c_void)).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(format!("RegisterClassW: {}", GetLastError().0));
        }
        crate::log_line(&format!(
            "teshis: sinif kayitli, hinst={:?}, ekran={}x{}, olcek={s}",
            hinst.0,
            GetSystemMetrics(SM_CXSCREEN),
            GetSystemMetrics(SM_CYSCREEN)
        ));

        // Sabit boyut: cerceve kalin degil, kucultme dugmesi var, topmost degil.
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: px(420.0, s),
            bottom: px(300.0, s),
        };
        AdjustWindowRectEx(&mut rc, style, false, WS_EX_APPWINDOW)
            .map_err(|e| format!("AdjustWindowRectEx: {e}"))?;
        let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
        let x = (GetSystemMetrics(SM_CXSCREEN) - ww) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - wh) / 2;

        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            CLASS_NAME,
            WINDOW_TITLE,
            style,
            x,
            y,
            ww,
            wh,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;
        HWND_MAIN.store(hwnd.0 as isize, Ordering::Relaxed);
        dark_title_bar(hwnd);

        create_fonts(s);
        create_edit(hwnd, s);
        SetTimer(Some(hwnd), TIMER_ID, 500, None);

        // Pencere = uygulama: her zaman gorunur. Baglanti kullanici `Connect`
        // demeden kurulmaz (acilista durum: `Not connected`).
        show(hwnd);

        // Mesaj dongusu + adlandirilmis olay (ikinci kopya pencereyi one getirir).
        let event = HANDLE(EVENT_HANDLE.load(Ordering::Relaxed) as *mut c_void);
        let handles = [event];
        let mut msg = MSG::default();
        loop {
            let ret = MsgWaitForMultipleObjects(Some(&handles), false, u32::MAX, QS_ALLINPUT);
            if ret == WAIT_OBJECT_0 {
                let _ = ResetEvent(event);
                show(hwnd);
            } else if ret == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return Ok(());
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            } else if ret == WAIT_FAILED {
                return Err(format!("MsgWaitForMultipleObjects: {}", GetLastError().0));
            }
        }
    }
}

/// Baslik cubugunu koyu temaya cevirir.
///
/// Windows 10 1809+ `DWMWA_USE_IMMERSIVE_DARK_MODE`, Windows 11 22000+
/// `DWMWA_CAPTION_COLOR` / `DWMWA_TEXT_COLOR` destekler. Desteklenmeyen
/// surumlerde cagri hata dondurur; sessizce yok sayilir (pencere calisir).
unsafe fn dark_title_bar(hwnd: HWND) {
    let on: i32 = 1;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &on as *const i32 as *const c_void,
        std::mem::size_of::<i32>() as u32,
    );
    let caption = C_BG;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_CAPTION_COLOR,
        &caption as *const COLORREF as *const c_void,
        std::mem::size_of::<COLORREF>() as u32,
    );
    let text = C_TEXT;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_TEXT_COLOR,
        &text as *const COLORREF as *const c_void,
        std::mem::size_of::<COLORREF>() as u32,
    );
}

unsafe fn show(hwnd: HWND) {
    // Pencere gorunurken tepsi ikonu olmaz (tepsi kalabaligi yapmama kurali).
    tray_remove(hwnd);
    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    // Bir pencerenin **ilk** ShowWindow cagrisi `nCmdShow`'i yok sayar ve
    // STARTUPINFO'daki `wShowWindow`'u kullanir. Ajan gizli/minimize konsoldan
    // baslatildiginda (script, `Start-Process`) pencere simge durumunda ya da
    // **tamamen gizli** acilir — olculdu: showCmd=2, IsIconic=true. Ikisi de
    // kabul edilemez: pencere gorunur olmali.
    if IsIconic(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    }
    if !IsWindowVisible(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    let _ = SetForegroundWindow(hwnd);
    if let Ok(edit) = GetDlgItem(Some(hwnd), ID_EDIT) {
        let _ = SetFocus(Some(edit));
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
}

// --- tepsi ----------------------------------------------------------------
/// Pencereyi gizler ve tepsi ikonunu ekler (bagliyken X / `Close`).
unsafe fn hide_to_tray(hwnd: HWND) {
    let _ = ShowWindow(hwnd, SW_HIDE);
    tray_add(hwnd);
    crate::log_line("tepsi: pencere gizlendi, surec arka planda calisiyor");
}

/// Tepsi ikonunu ekler. Yalniz pencere gizliyken cagrilir; ikinci kez eklenmez.
unsafe fn tray_add(hwnd: HWND) {
    if TRAY_ADDED.swap(true, Ordering::Relaxed) {
        return;
    }
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAYICON,
        hIcon: HICON(TRAY_ICON.load(Ordering::Relaxed) as *mut c_void),
        ..Default::default()
    };
    let tip: Vec<u16> = "System Dashboard".encode_utf16().collect();
    let cap = nid.szTip.len() - 1;
    let n = tip.len().min(cap);
    nid.szTip[..n].copy_from_slice(&tip[..n]);

    let ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
    crate::log_line(&format!("tepsi: Shell_NotifyIconW(NIM_ADD) -> {ok}"));
    if !ok {
        // Kabuk hazir degilse (oturum kapaniyor) ikon yok sayilir; pencere gizli kalir.
        TRAY_ADDED.store(false, Ordering::Relaxed);
    }
}

/// Tepsi ikonunu siler (pencere gorunur oldu veya surec cikiyor).
unsafe fn tray_remove(hwnd: HWND) {
    if !TRAY_ADDED.swap(false, Ordering::Relaxed) {
        return;
    }
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        ..Default::default()
    };
    let ok = Shell_NotifyIconW(NIM_DELETE, &nid).as_bool();
    crate::log_line(&format!("tepsi: Shell_NotifyIconW(NIM_DELETE) -> {ok}"));
}

/// Sag tik menusu: `Open` / `Disconnect` / `Quit`.
///
/// `TrackPopupMenu` + `TPM_RETURNCMD`: secim dogrudan donus degerinde gelir, bu
/// yuzden `WM_COMMAND` islenmez. Menu acilmadan once pencere on plana alinir ve
/// menu kapandiktan sonra `WM_NULL` gonderilir; bu klasik `Shell_NotifyIcon`
/// hilesi olmadan menu ilk tikin ardindan kendiliginden kayboluyor.
unsafe fn tray_menu(hwnd: HWND) {
    let menu = match CreatePopupMenu() {
        Ok(m) => m,
        Err(_) => return,
    };
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_OPEN as usize, w!("Open"));
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_DISCONNECT as usize, w!("Disconnect"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_QUIT as usize, w!("Quit"));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        pt.x,
        pt.y,
        None,
        hwnd,
        None,
    )
    .0 as i32;
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);

    match cmd {
        ID_TRAY_OPEN => show(hwnd),
        ID_TRAY_DISCONNECT => {
            // Baglanti kesilir, surec ve pencere kalir (durum: `Not connected`).
            disconnect();
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        ID_TRAY_QUIT => {
            // Gercek cikis: ikon `WM_DESTROY`'da silinir, mesaj dongusu biter.
            let _ = DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe fn create_fonts(s: f32) {
    let make = |height: f32, weight: i32, face: PCWSTR| -> HFONT {
        CreateFontW(
            -px(height, s),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (FF_DONTCARE.0 | VARIABLE_PITCH.0) as u32,
            face,
        )
    };

    FONT_LABEL.store(
        make(11.0, FW_SEMIBOLD.0 as i32, w!("Segoe UI")).0 as isize,
        Ordering::Relaxed,
    );
    FONT_DIGITS.store(
        make(40.0, FW_BOLD.0 as i32, w!("Consolas")).0 as isize,
        Ordering::Relaxed,
    );
    FONT_BODY.store(
        make(13.0, 400, w!("Segoe UI")).0 as isize,
        Ordering::Relaxed,
    );
    FONT_BUTTON.store(
        make(12.0, FW_SEMIBOLD.0 as i32, w!("Segoe UI")).0 as isize,
        Ordering::Relaxed,
    );
    FONT_STATUS.store(
        make(12.0, 400, w!("Segoe UI")).0 as isize,
        Ordering::Relaxed,
    );
    BRUSH_FIELD.store(CreateSolidBrush(C_BG).0 as isize, Ordering::Relaxed);
}

/// `FONT_BODY` ile bir satirin hucre yuksekligi (px).
unsafe fn body_text_height() -> i32 {
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let old = SelectObject(mem, font(&FONT_BODY).into());
    let wide: Vec<u16> = "Ag".encode_utf16().collect();
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(mem, &wide, &mut sz);
    SelectObject(mem, old);
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
    sz.cy.max(1)
}

/// Sifre alani.
///
/// **Dikey ortalama:** tek satirli EDIT metni istemci alaninin **ustune** yapisik
/// cizer. Bu yuzden kontrol, cerceve icinde tam metin yuksekliginde olusturulup
/// dikeyde ortalanir: ust ve alt bosluk esittir. Alanin zemini `draw()` icinde
/// `C_BG` ile boyandigi icin kontrolun arka planiyla dikissiz birlesir.
unsafe fn create_edit(hwnd: HWND, s: f32) {
    let l = layout();
    let frame_h = l.edit_frame.bottom - l.edit_frame.top;
    let text_h = body_text_height();
    let h = text_h + px(2.0, s);
    let top = l.edit_frame.top + (frame_h - h) / 2;
    let left = l.edit_frame.left + px(6.0, s);
    // Sagda goz ikonuna yer birak: metin ikonun altina girmesin.
    let right = l.edit_frame.right - px(36.0, s);

    let style = WS_CHILD
        | WS_VISIBLE
        | WS_TABSTOP
        | WINDOW_STYLE(ES_PASSWORD as u32)
        | WINDOW_STYLE(ES_AUTOHSCROLL as u32);

    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let edit = match CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("EDIT"),
        w!(""),
        style,
        left,
        top,
        right - left,
        h,
        Some(hwnd),
        Some(HMENU(ID_EDIT as isize as *mut c_void)),
        Some(hinst.into()),
        None,
    ) {
        Ok(h) => h,
        Err(_) => return,
    };

    EDIT_HWND.store(edit.0 as isize, Ordering::Relaxed);
    let f = font(&FONT_BODY);
    SendMessageW(
        edit,
        WM_SETFONT,
        Some(WPARAM(f.0 as usize)),
        Some(LPARAM(1)),
    );
    // Nokta karakteri acikca `•`: varsayilan karakter surumden surume degismesin.
    SendMessageW(
        edit,
        EM_SETPASSWORDCHAR,
        Some(WPARAM(PASSWORD_CHAR)),
        Some(LPARAM(0)),
    );

    // Kayitli sifre varsa alan **bos gorunmesin**: uzunlugu kadar nokta yaz.
    // Yer tutucu oldugu icin `Save` bunu sifre sanmaz (bkz. `save_password`).
    if let Some(n) = config::password_len() {
        if n > 0 {
            let dots: Vec<u16> = std::iter::repeat(PASSWORD_CHAR as u16).take(n).collect();
            let s = String::from_utf16_lossy(&dots);
            let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = SetWindowTextW(edit, PCWSTR(wide.as_ptr()));
            PLACEHOLDER.store(true, Ordering::Relaxed);
            // Alana dokununca yer tutucuyu sil.
            let _ = SetWindowSubclass(edit, Some(edit_subclass), 1, 0);
        }
    }
}

/// Sifre alaninin alt sinif yordami: kullanici alana tiklayip yazmaya baslayinca
/// yer tutucu noktalari silinir. Ust pencerenin `WM_COMMAND`'ini kullanmiyoruz —
/// o yol pencere olusumunu bozuyordu.
unsafe extern "system" fn edit_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // WM_SETFOCUS = 0x0007, WM_KEYDOWN = 0x0100, WM_CHAR = 0x0102
    if msg == 0x0007 || msg == 0x0100 || msg == 0x0102 {
        clear_placeholder();
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

/// Yer tutucu noktalari siler (kullanici alana tiklayinca cagrilir).
unsafe fn clear_placeholder() {
    if !PLACEHOLDER.swap(false, Ordering::Relaxed) {
        return;
    }
    let h = EDIT_HWND.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    let _ = SetWindowTextW(HWND(h as *mut c_void), w!(""));
}

/// `Show` dugmesi: basili tutulurken sifre duz metin, birakilinca tekrar maskeli.
unsafe fn set_password_visible(visible: bool) {
    let h = EDIT_HWND.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    let edit = HWND(h as *mut c_void);
    let ch = if visible { 0 } else { PASSWORD_CHAR };
    SendMessageW(edit, EM_SETPASSWORDCHAR, Some(WPARAM(ch)), Some(LPARAM(0)));
    let _ = InvalidateRect(Some(edit), None, true);
}

// --- cizim ----------------------------------------------------------------
unsafe fn fill(hdc: HDC, r: &RECT, color: COLORREF) {
    let br = CreateSolidBrush(color);
    FillRect(hdc, r, br);
    let _ = DeleteObject(br.into());
}

unsafe fn frame(hdc: HDC, r: &RECT, color: COLORREF) {
    let pen = CreatePen(PS_SOLID, 1, color);
    let old_pen = SelectObject(hdc, pen.into());
    let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
    let _ = Rectangle(hdc, r.left, r.top, r.right, r.bottom);
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    let _ = DeleteObject(pen.into());
}

unsafe fn card(hdc: HDC, r: &RECT) {
    fill(hdc, r, C_CARD);
    frame(hdc, r, C_BORDER);
}

unsafe fn text(hdc: HDC, s: &str, x: i32, y: i32, color: COLORREF, f: HFONT) {
    let old = SelectObject(hdc, f.into());
    SetTextColor(hdc, color);
    SetBkMode(hdc, TRANSPARENT);
    let wide: Vec<u16> = s.encode_utf16().collect();
    let _ = TextOutW(hdc, x, y, &wide);
    SelectObject(hdc, old);
}

/// Harf aralikli metin (GDI'de letter-spacing yok; karakter karakter cizilir).
unsafe fn text_spaced(
    hdc: HDC,
    s: &str,
    x: i32,
    y: i32,
    color: COLORREF,
    f: HFONT,
    extra: i32,
) -> i32 {
    let old = SelectObject(hdc, f.into());
    SetTextColor(hdc, color);
    SetBkMode(hdc, TRANSPARENT);
    let mut cx = x;
    for ch in s.chars() {
        let wide: Vec<u16> = ch.to_string().encode_utf16().collect();
        let _ = TextOutW(hdc, cx, y, &wide);
        let mut sz = SIZE::default();
        let _ = GetTextExtentPoint32W(hdc, &wide, &mut sz);
        cx += sz.cx + extra;
    }
    SelectObject(hdc, old);
    cx
}

/// Metnin **murekkep (ink) kutusu**: `(genislik, ust, alt)` — hucre ustune gore px.
///
/// `GetTextExtentPoint32W` yalnizca hucre yuksekligini verir; harflerin gercekte
/// kapladigi alan bundan kucuktur ve harfe gore degisir ("Copy" alt uzantili,
/// "Save" degil). Hucre yuksekligiyle ortalama, yaziyi gozle gorulur sekilde
/// yukari kaydiriyordu. Bu yuzden metin gecici bir bitmap'e cizilip dolu satirlar
/// taranir; ortalama gercek murekkep kutusuna gore yapilir.
unsafe fn ink_metrics(hdc: HDC, s: &str, f: HFONT) -> (i32, i32, i32) {
    let old = SelectObject(hdc, f.into());
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &wide, &mut sz);
    SelectObject(hdc, old);
    let (w, cy) = (sz.cx.max(1), sz.cy.max(1));

    const PAD: i32 = 4;
    let (bw, bh) = (w + PAD * 2, cy + PAD * 2);
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, bw, bh);
    let old_bmp = SelectObject(mem, bmp.into());
    let black = CreateSolidBrush(rgb(0, 0, 0));
    FillRect(
        mem,
        &RECT {
            left: 0,
            top: 0,
            right: bw,
            bottom: bh,
        },
        black,
    );
    let _ = DeleteObject(black.into());

    let old_f = SelectObject(mem, f.into());
    SetTextColor(mem, rgb(255, 255, 255));
    SetBkMode(mem, TRANSPARENT);
    let _ = TextOutW(mem, PAD, PAD, &wide);
    SelectObject(mem, old_f);

    let (mut top, mut bottom) = (-1i32, -1i32);
    for y in 0..bh {
        let mut hit = false;
        for x in 0..bw {
            let p = GetPixel(mem, x, y);
            // 0 = siyah zemin, 0xFFFFFFFF = CLR_INVALID.
            if p.0 != 0 && p.0 != u32::MAX {
                hit = true;
                break;
            }
        }
        if hit {
            if top < 0 {
                top = y;
            }
            bottom = y;
        }
    }

    SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);

    if top < 0 {
        return (w, 0, cy - 1);
    }
    (w, top - PAD, bottom - PAD)
}

unsafe fn text_width(hdc: HDC, s: &str, f: HFONT) -> i32 {
    let old = SelectObject(hdc, f.into());
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &wide, &mut sz);
    SelectObject(hdc, old);
    sz.cx
}

unsafe fn label(hdc: HDC, s: &str, x: f32, y: f32, sc: f32) {
    text_spaced(
        hdc,
        s,
        px(x, sc),
        px(y, sc),
        C_MUTED,
        font(&FONT_LABEL),
        px(1.1, sc),
    );
}

unsafe fn right_label(hdc: HDC, s: &str, right: f32, y: f32, sc: f32, color: COLORREF) {
    let f = font(&FONT_LABEL);
    let w = text_width(hdc, s, f);
    text(hdc, s, px(right, sc) - w, px(y, sc), color, f);
}

unsafe fn digits(hdc: HDC, s: &str, x: f32, y: f32, sc: f32) {
    text_spaced(
        hdc,
        s,
        px(x, sc),
        px(y, sc),
        C_ACCENT,
        font(&FONT_DIGITS),
        px(2.0, sc),
    );
}

unsafe fn button(hdc: HDC, r: &RECT, s: &str, hover: bool, pressed: bool, sc: f32) {
    let (bg, fg) = if pressed {
        (C_ACCENT, C_BG)
    } else if hover {
        (C_HOVER, C_TEXT)
    } else {
        (C_CARD, C_TEXT)
    };
    let br = CreateSolidBrush(bg);
    let pen = CreatePen(PS_SOLID, 1, C_ACCENT);
    let old_brush = SelectObject(hdc, br.into());
    let old_pen = SelectObject(hdc, pen.into());
    let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, px(8.0, sc), px(8.0, sc));
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    let _ = DeleteObject(br.into());
    let _ = DeleteObject(pen.into());

    let f = font(&FONT_BUTTON);
    let (w, ink_top, ink_bottom) = ink_metrics(hdc, s, f);
    let x = r.left + ((r.right - r.left) - w) / 2;
    // Murekkep kutusunun merkezi dugme merkezine oturur (olcum: +-1 px).
    let ink_h = (ink_bottom - ink_top + 1).max(1);
    let y = r.top + ((r.bottom - r.top) - ink_h) / 2 - ink_top;
    text(hdc, s, x, y, fg, f);
}

/// Sifre alaninin **icindeki** goz ikonu (standart gorunum: cerceve yok, sadece glif).
/// Basili tutulunca sifre gorunur; ikon aksan rengine doner.
unsafe fn eye_glyph(hdc: HDC, r: &RECT, color: COLORREF, sc: f32) {
    let cx = (r.left + r.right) / 2;
    let cy = (r.top + r.bottom) / 2;
    let ew = px(18.0, sc).max(10);
    let eh = px(11.0, sc).max(7);
    let stroke = px(1.5, sc).max(1);

    // Goz dis hatti: yatay elips. Ici alan zeminiyle dolu ki metin gorunmesin.
    let pen = CreatePen(PS_SOLID, stroke, color);
    let brush = CreateSolidBrush(C_BG);
    let old_pen = SelectObject(hdc, pen.into());
    let old_brush = SelectObject(hdc, brush.into());
    let _ = Ellipse(hdc, cx - ew / 2, cy - eh / 2, cx + ew / 2, cy + eh / 2);
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    let _ = DeleteObject(pen.into());
    let _ = DeleteObject(brush.into());

    // Goz bebegi.
    let pupil = CreateSolidBrush(color);
    let old_brush = SelectObject(hdc, pupil.into());
    let pr = px(3.0, sc).max(2);
    let _ = Ellipse(hdc, cx - pr, cy - pr, cx + pr, cy + pr);
    SelectObject(hdc, old_brush);
    let _ = DeleteObject(pupil.into());
}

unsafe fn status_row(hdc: HDC, sc: f32) {
    let st = status();
    let (label_text, color) = match st {
        Status::Connected => ("Connected", C_ACCENT),
        Status::Waiting => ("Waiting for device\u{2026}", C_MUTED),
        Status::Connecting => ("Connecting\u{2026}", C_MUTED),
        Status::NotConnected => ("Not connected", C_MUTED),
    };

    let cx = px(37.0, sc);
    let cy = px(258.0, sc);
    let rad = px(3.5, sc).max(2);
    let br = CreateSolidBrush(if st == Status::Connected { color } else { C_BG });
    let pen = CreatePen(PS_SOLID, 1, color);
    let old_brush = SelectObject(hdc, br.into());
    let old_pen = SelectObject(hdc, pen.into());
    let _ = Ellipse(hdc, cx - rad, cy - rad, cx + rad, cy + rad);
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    let _ = DeleteObject(br.into());
    let _ = DeleteObject(pen.into());

    text(
        hdc,
        label_text,
        px(46.0, sc),
        px(251.0, sc),
        color,
        font(&FONT_STATUS),
    );
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);

    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (cw, ch) = (rc.right.max(1), rc.bottom.max(1));

    // Cift tampon: titremesiz cizim.
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, cw, ch);
    let old_bmp = SelectObject(mem, bmp.into());

    draw(mem, cw, ch);

    let _ = BitBlt(hdc, 0, 0, cw, ch, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);

    LAST_KEY.store(paint_key(), Ordering::Relaxed);
}

/// Tum pencere icerigi. `WM_PAINT` (bellek DC'si uzerinden) ve `WM_PRINTCLIENT`
/// (PrintWindow / ekran goruntusu) ayni yolu kullanir.
unsafe fn draw(hdc: HDC, cw: i32, ch: i32) {
    let l = layout();
    let sc = l.scale;
    let hover = HOVER.load(Ordering::Relaxed);
    let show_held = SHOW_HELD.load(Ordering::Relaxed);

    fill(
        hdc,
        &RECT {
            left: 0,
            top: 0,
            right: cw,
            bottom: ch,
        },
        C_BG,
    );

    card(hdc, &l.card_code);
    card(hdc, &l.card_pass);

    label(hdc, "CONNECTION CODE", 34.0, 32.0, sc);
    digits(hdc, code_str(), 34.0, 50.0, sc);
    button(hdc, &l.copy_btn, "Copy", hover == H_COPY, false, sc);

    label(hdc, "PASSWORD", 34.0, 148.0, sc);
    // Alan zemini: EDIT kontrolunun arka planiyla ayni renk (dikissiz).
    fill(hdc, &l.edit_frame, C_BG);
    frame(hdc, &l.edit_frame, C_BORDER);
    eye_glyph(hdc, &l.show_btn, if show_held { C_ACCENT } else { C_MUTED }, sc);
    button(hdc, &l.save_btn, "Save", hover == H_SAVE, false, sc);

    status_row(hdc, sc);
    let connect_label = if connect_requested() {
        "Disconnect"
    } else {
        "Connect"
    };
    button(
        hdc,
        &l.connect_btn,
        connect_label,
        hover == H_CONNECT,
        false,
        sc,
    );
    button(hdc, &l.close_btn, "Close", hover == H_CLOSE, false, sc);

    if let Some(msg) = toast_text() {
        right_label(hdc, &msg, 386.0, 228.0, sc, C_ACCENT);
    }
}

// --- toast ----------------------------------------------------------------
pub fn toast(msg: &str) {
    if let Ok(mut g) = TOAST.lock() {
        *g = Some((msg.to_string(), Instant::now()));
    }
    if let Some(h) = hwnd_main() {
        unsafe {
            let _ = InvalidateRect(Some(h), None, false);
        }
    }
}

fn toast_text() -> Option<String> {
    let g = TOAST.lock().ok()?;
    let (msg, at) = g.as_ref()?;
    if at.elapsed() > Duration::from_secs(3) {
        None
    } else {
        Some(msg.clone())
    }
}

fn paint_key() -> u32 {
    let st = STATUS.load(Ordering::Relaxed) as u32;
    let toast = toast_text().is_some() as u32;
    let hover = HOVER.load(Ordering::Relaxed) as u32;
    let show = SHOW_HELD.load(Ordering::Relaxed) as u32;
    st | (toast << 4) | (hover << 8) | (show << 12)
}

// --- eylemler -------------------------------------------------------------
unsafe fn copy_code() {
    let text = code_str();
    if OpenClipboard(None).is_err() {
        return;
    }
    let _ = EmptyClipboard();
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0u16)).collect();
    let bytes = wide.len() * 2;
    if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
        let p = GlobalLock(mem);
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, p as *mut u8, bytes);
            let _ = GlobalUnlock(mem);
            let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(mem.0)));
        }
    }
    let _ = CloseClipboard();
}

unsafe fn save_password(hwnd: HWND) {
    // Alan yalniz yer tutucu noktalari gosteriyorsa sifre degismedi.
    if PLACEHOLDER.load(Ordering::Relaxed) {
        toast("Password unchanged");
        return;
    }
    let edit = match GetDlgItem(Some(hwnd), ID_EDIT) {
        Ok(h) => h,
        Err(_) => return,
    };
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(edit, &mut buf);
    let pw = String::from_utf16_lossy(&buf[..n.max(0) as usize]);

    if pw.is_empty() {
        toast("Password is empty");
        return;
    }

    match config::store_password(&pw, code_str()) {
        Ok(()) => {
            // Alan **bos kalmaz**: sifre alanda durur, `ES_PASSWORD` karakter
            // sayisi kadar `•` gosterir. `Show` basili tutulunca duz metin.
            SHOW_HELD.store(false, Ordering::Relaxed);
            set_password_visible(false);
            // Yeni anahtar bellekteki eski anahtarin yerine gecer: calisan oturumu
            // kes ve ayni surec icinde yeni sifreyle yeniden baglan.
            net::request_reconnect();
            toast("Password saved");
        }
        Err(e) => toast(&format!("Error: {e}")),
    }
}

unsafe fn click(hwnd: HWND, lp: LPARAM) {
    let (x, y) = point(lp);
    let l = layout();

    if inside(&l.copy_btn, x, y) {
        copy_code();
        toast("Code copied");
    } else if inside(&l.save_btn, x, y) {
        save_password(hwnd);
    } else if inside(&l.connect_btn, x, y) {
        if connect_requested() {
            disconnect();
        } else {
            request_connect();
        }
    } else if inside(&l.close_btn, x, y) {
        // `Close` X ile ayni kurali izler: bagliyken gizler, bagli degilken cikar.
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        return;
    }

    let _ = InvalidateRect(Some(hwnd), None, false);
}

unsafe fn hover(hwnd: HWND, lp: LPARAM) {
    let (x, y) = point(lp);
    let l = layout();

    let next = if inside(&l.copy_btn, x, y) {
        H_COPY
    } else if inside(&l.save_btn, x, y) {
        H_SAVE
    } else if inside(&l.show_btn, x, y) {
        H_SHOW
    } else if inside(&l.connect_btn, x, y) {
        H_CONNECT
    } else if inside(&l.close_btn, x, y) {
        H_CLOSE
    } else {
        H_NONE
    };

    if HOVER.swap(next, Ordering::Relaxed) != next {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }

    // Imlec pencereden cikinca hover'i sifirla.
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = TrackMouseEvent(&mut tme);
}

unsafe fn tick(hwnd: HWND) {
    if let Ok(mut g) = TOAST.lock() {
        if let Some((_, at)) = g.as_ref() {
            if at.elapsed() > Duration::from_secs(3) {
                *g = None;
            }
        }
    }
    let key = paint_key();
    if LAST_KEY.swap(key, Ordering::Relaxed) != key {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

// --- pencere yordami ------------------------------------------------------
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_PRINTCLIENT => {
            let hdc = HDC(wp.0 as *mut c_void);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            draw(hdc, rc.right.max(1), rc.bottom.max(1));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // TEST: WM_COMMAND kolu kapali
        WM_CLOSE => {
            // Bagliyken X = arka plana gec: pencere gizlenir, surec kare gondermeye
            // devam eder, tepsi ikonu gorunur. Bagli degilken X = gercek cikis.
            if connect_requested() {
                hide_to_tray(hwnd);
            } else {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_TRAYICON => {
            // `lp` = kabuk mesaji (NOTIFYICON_VERSION_4 kullanilmadigi icin alt 16 bit).
            match (lp.0 & 0xFFFF) as u32 {
                WM_LBUTTONUP => show(hwnd),
                WM_RBUTTONUP => tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_SHOW_SETTINGS => {
            show(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            tick(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            hover(hwnd, lp);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if HOVER.swap(H_NONE, Ordering::Relaxed) != H_NONE {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            // `Show`: basili tutuldugu surece sifre duz metin.
            let (x, y) = point(lp);
            let l = layout();
            if inside(&l.show_btn, x, y) {
                SHOW_HELD.store(true, Ordering::Relaxed);
                set_password_visible(true);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if SHOW_HELD.swap(false, Ordering::Relaxed) {
                set_password_visible(false);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            click(hwnd, lp);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut c_void);
            SetTextColor(hdc, C_TEXT);
            SetBkColor(hdc, C_BG);
            LRESULT(BRUSH_FIELD.load(Ordering::Relaxed))
        }
        WM_SETCURSOR => {
            if let Ok(cursor) = LoadCursorW(None, IDC_ARROW) {
                SetCursor(Some(cursor));
            }
            LRESULT(1)
        }
        WM_DESTROY => {
            // Tepsi ikonu surecle birlikte olmemeli: once sil.
            tray_remove(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
