//! Ikon + surum bilgisini exe'ye gömer.
//!
//! `winres` crate'i kullanılmıyor: bu makinede crates.io'ya ağ erişimi yok, crate
//! indirilemiyor. Bunun yerine kaynak betiği (`app.rc`) doğrudan araç zincirindeki
//! MinGW `windres` ile COFF nesnesine derlenip link argümanı olarak veriliyor.
//!
//! Gömülenler:
//! - `agent/assets/app_icon.ico` (cyan 270° yay) — ikon kimliği 1 (Explorer'ın kullandığı en küçük kimlik)
//! - VERSIONINFO: ProductName "System Dashboard", CompanyName "Pamuk Tech"

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const VERSION: &str = "2.0.2";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    let ico = manifest.join("assets").join("app_icon.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    if !ico.is_file() {
        println!(
            "cargo:warning=app_icon.ico bulunamadi ({}); ikon gomulmeden derleniyor",
            ico.display()
        );
        return;
    }
    let ico = ico.canonicalize().unwrap_or(ico);
    // .rc icinde ters bolu kacis derdi olmasin: ileri bolu kullan.
    // `canonicalize()` Windows'ta `\\?\` onekini ekler; MinGW `windres` bu oneki
    // cozemez, bu yuzden onek atilir.
    let ico_rc = ico.display().to_string().replace('\\', "/");
    let ico_rc = ico_rc.strip_prefix("//?/").unwrap_or(&ico_rc).to_string();

    let rc_path = out.join("app.rc");
    fs::write(&rc_path, rc_script(&ico_rc)).expect("app.rc yazilamadi");

    let res_path = out.join("app.res");
    let windres = find_windres().expect(
        "windres bulunamadi: MSYS2 ucrt64/bin PATH'te olmali (ikon gomme icin gerekli)",
    );
    let mut cmd = Command::new(&windres);
    cmd.arg("--input")
        .arg(&rc_path)
        .arg("--output")
        .arg(&res_path)
        .arg("--output-format=coff");
    // Bu makinede MSYS2 gcc'si bozuk (`cc1.exe` yuklenemiyor, exit 127) ve windres
    // varsayilan olarak `gcc -E` ile on islem yapar -> "preprocessing failed".
    // `.rc` dosyasinda on islem yonergesi (#include/#define) yok; bu yuzden kimlik
    // islevi goren `cat` on islemci olarak verilir. `--use-temp-file` popen yerine
    // gecici dosya kullanir (popen yolu bu makinede komutu bulamiyor).
    if let Some(cat) = find_cat() {
        cmd.arg("--use-temp-file")
            .arg(format!("--preprocessor={}", cat.display()));
    }
    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("windres calistirilamadi ({}): {e}", windres.display()));
    if !status.success() {
        panic!("windres basarisiz: {status}");
    }

    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}

fn rc_script(ico: &str) -> String {
    let (a, b, c, d) = version_tuple();
    format!(
        r#"1 ICON "{ico}"

1 VERSIONINFO
FILEVERSION {a},{b},{c},{d}
PRODUCTVERSION {a},{b},{c},{d}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Pamuk Tech"
      VALUE "FileDescription", "System Dashboard"
      VALUE "FileVersion", "{VERSION}"
      VALUE "InternalName", "SystemDashboard"
      VALUE "LegalCopyright", "Pamuk Tech"
      VALUE "OriginalFilename", "SystemDashboard.exe"
      VALUE "ProductName", "System Dashboard"
      VALUE "ProductVersion", "{VERSION}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn version_tuple() -> (u16, u16, u16, u16) {
    let mut it = VERSION.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    (
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
    )
}

/// `windres`'i PATH'te, yoksa bilinen MSYS2 konumlarinda arar.
fn find_windres() -> Option<PathBuf> {
    if Command::new("windres")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Some(PathBuf::from("windres"));
    }
    for p in [
        r"C:\msys64\ucrt64\bin\windres.exe",
        r"C:\msys64\mingw64\bin\windres.exe",
        r"C:\msys64\usr\bin\windres.exe",
    ] {
        let p = Path::new(p);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

/// Kimlik islevi goren on islemci (`cat`): `.rc` icinde on islem yonergesi yok.
fn find_cat() -> Option<PathBuf> {
    for p in [
        r"C:\msys64\usr\bin\cat.exe",
        r"C:\Program Files\Git\usr\bin\cat.exe",
        r"C:\msys64\ucrt64\bin\cat.exe",
    ] {
        let p = Path::new(p);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}
