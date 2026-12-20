//! GPU sensoru — **saticidan bagimsiz** (NVIDIA / AMD / Intel).
//!
//! | Metrik      | Kaynak                                                                    | Kapsam |
//! |-------------|---------------------------------------------------------------------------|--------|
//! | Yuk %       | PDH `\GPU Engine(*)\Utilization Percentage`, LUID'e gore toplanir          | tumu   |
//! | VRAM        | PDH `\GPU Adapter Memory(*)\Dedicated Usage` (sistem geneli) + DXGI Budget | tumu   |
//! | Ad + satici | DXGI `IDXGIAdapter1::GetDesc1` -> Description / VendorId                   | tumu   |
//! | Sicaklik    | NVIDIA: NVML · AMD: ADL (best-effort) · Intel: yok                         | kismi  |
//!
//! VRAM notu: `IDXGIAdapter3::QueryVideoMemoryInfo` **cagiran surecin** kullanimini
//! dondurur (ajan bos oldugu icin hep ~0). Bu yuzden `vramUsed` sistem geneli PDH
//! `Dedicated Usage` sayacindan okunur; sayac yoksa DXGI `CurrentUsage`'a dusulur.
//! `vramTotal` DXGI `Budget` (yoksa `DedicatedVideoMemory`).
//!
//! Bellek notu: NVML her karede init edilip okuma sonrasi kapatilir (~12 ms). Kalici
//! tutuldugunda ~21 MB private bellek kapliyordu; bu sayede RSS 44 MB -> ~21,7 MB.
//!
//! Kurallar:
//! - PDH ornek adi `pid_1234_luid_0x<High>_0x<Low>_phys_0_eng_0_engtype_3D` bicimindedir;
//!   ayni LUID'in **tum motorlari toplanir**, sonuc 100'e kirpilir.
//! - Okunamayan deger `None` (JSON'da `null`) — uydurma 0 yazilmaz.
//! - Birden cok adaptor: **ayrik GPU** (nvidia/amd) `gpu` alanina, hepsi `gpu.all[]`'a.
//!   Ayrik GPU yoksa entegre (intel) gosterilir. Yuk siralamasi yalniz ayni sinif icinde.
//! - DXGI ayni fiziksel adaptoru iki kez dondurebilir (farkli LUID, ayni cihaz kimligi);
//!   PDH'de sayaci olmayan kopya `gpu.all[]`'a **girmez** (bkz. `is_phantom`).
//! - `SYSDASH_TRACE=1` her okumada PDH ornek adlarini ve adaptor LUID'lerini stderr'e yazar.

use std::collections::HashMap;

use std::time::{Duration, Instant};

use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use nvml_wrapper::Nvml;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIAdapter3, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};

use crate::frame::{Gpu, GpuAll};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
/// PDH_MORE_DATA — tampon yetmedi, `size` gercek boyutu tasir.
const PDH_MORE_DATA: u32 = 0x8000_07D2;

struct Adapter {
    name: String,
    vendor: &'static str,
    /// `(HighPart, LowPart)` — PDH ornek adiyla eslesmek icin.
    luid: (u32, u32),
    /// `(VendorId, DeviceId, SubSysId, Revision)` — DXGI ayni fiziksel adaptoru
    /// farkli LUID'lerle iki kez dondurebiliyor; cihaz kimligi bu kopyalari
    /// tanimak icin tutulur (bkz. `is_phantom`).
    device: (u32, u32, u32, u32),
    /// DXGI `CurrentUsage` (yalniz bu surec) — PDH sayaci yoksa yedek.
    vram_used: Option<f64>,
    vram_total: Option<f64>,
}

pub struct GpuSensor {
    engine: Option<PdhQuery>,
    mem: Option<PdhQuery>,
    adl: Option<adl::Adl>,
    adapters: Vec<Adapter>,
    /// NVML **tembel** yuklenir: ilk kare isteginde (yani `Connect` sonrasi) bir kez
    /// yuklenir ve surec boyunca kalir. Boylece bos duran uygulama 21 MB'lik
    /// nvml.dll'i tasimaz; bagliyken de kare basina init/shutdown (~12 ms) odenmez.
    /// `None` = henuz denenmedi, `Some(None)` = NVIDIA yok / init basarisiz.
    nvml: Option<Option<Nvml>>,
    has_nvidia: bool,
    /// GPU sayaclari pahali (PDH tum ornekleri dolasiyor, ~70 ms): 6 sn'de bir okunur.
    last_read: Instant,
    cached: Option<Gpu>,
}

impl GpuSensor {
    pub fn new() -> Self {
        let adapters = enumerate_adapters();
        let has = |v: &str| adapters.iter().any(|a| a.vendor == v);
        let has_nvidia = has("nvidia");

        // ADL yalnizca AMD adaptor varsa denenir (atiadlxx.dll yoksa None).
        let adl = if has("amd") { adl::Adl::load() } else { None };

        Self {
            engine: PdhQuery::open(w!("\\GPU Engine(*)\\Utilization Percentage")),
            mem: PdhQuery::open(w!("\\GPU Adapter Memory(*)\\Dedicated Usage")),
            adl,
            adapters,
            nvml: None,
            has_nvidia,
            last_read: Instant::now() - Duration::from_secs(60),
            cached: None,
        }
    }

    /// PDH yuzde sayaci iki ornek ister: ilk ornek burada alinir, ikincisi `read()`'de.
    pub fn warm_up(&mut self) {
        for q in [self.engine.as_ref(), self.mem.as_ref()].into_iter().flatten() {
            q.collect();
        }
    }

    pub fn read(&mut self) -> Option<Gpu> {
        if self.adapters.is_empty() {
            return None;
        }
        // 6 sn icinde tekrar sorulursa son deger doner (PDH ~70 ms suruyor).
        if self.last_read.elapsed() < Duration::from_secs(6) {
            if let Some(g) = &self.cached {
                return Some(g.clone());
            }
        }

        let loads = self.engine.as_ref().and_then(|q| q.sample()).unwrap_or_default();
        // Sistem geneli VRAM (bayt), LUID basina.
        let mem = self.mem.as_ref().and_then(|q| q.sample()).unwrap_or_default();
        let trace = std::env::var_os("SYSDASH_TRACE").is_some();

        // NVML tembel: ilk karede bir kez yuklenir, sonra kalir.
        if self.nvml.is_none() {
            let has = self.has_nvidia;
            self.nvml = Some(if has { Nvml::init().ok() } else { None });
        }
        let nvml = self.nvml.as_ref().and_then(|o| o.as_ref());

        // DXGI hayalet kopyalarini at (bkz. `is_phantom`).
        let keep: Vec<usize> = (0..self.adapters.len())
            .filter(|&i| !is_phantom(&self.adapters, i, &loads))
            .collect();
        let nvidia_count = keep
            .iter()
            .filter(|&&i| self.adapters[i].vendor == "nvidia")
            .count();

        let mut all: Vec<GpuAll> = Vec::with_capacity(keep.len());
        for &i in &keep {
            let a = &self.adapters[i];
            let pct = loads.get(&a.luid).copied().unwrap_or(0.0).clamp(0.0, 100.0);
            let temp = match a.vendor {
                "nvidia" => nvml_temp(nvml, &a.name, nvidia_count),
                "amd" => self.adl.as_ref().and_then(|d| d.temperature()),
                _ => None,
            };
            let vram_used = mem
                .get(&a.luid)
                .map(|bytes| round1(bytes / GIB))
                .or(a.vram_used);
            if trace {
                eprintln!(
                    "gpu adapter name={:?} vendor={} luid=0x{:08X}:0x{:08X} pct={:.1} temp={:?} vram={:?}/{:?}",
                    a.name, a.vendor, a.luid.0, a.luid.1, pct, temp, vram_used, a.vram_total
                );
            }
            all.push(GpuAll {
                pct: round1(pct),
                temp: temp.map(round1),
                vram_used,
                vram_total: a.vram_total,
                name: a.name.clone(),
                vendor: a.vendor.to_string(),
            });
        }

        // ONCE ayrik GPU (nvidia/amd), sonra yuk. Eskiden yuk once geliyordu ve
        // entegre Intel bazi saniyelerde daha yuklu gorununce kart saniyede bir
        // NVIDIA <-> Intel arasinda zipliyordu. Kullanici harici GPU'yu gormek istiyor.
        if all.is_empty() {
            return None;
        }
        let mut best = 0usize;
        for i in 1..all.len() {
            let (pi, ri) = (all[i].pct, vendor_rank(&all[i].vendor));
            let (pb, rb) = (all[best].pct, vendor_rank(&all[best].vendor));
            if ri > rb || (ri == rb && pi > pb) {
                best = i;
            }
        }

        let p = all[best].clone();
        let g = Gpu {
            pct: p.pct,
            temp: p.temp,
            vram_used: p.vram_used,
            vram_total: p.vram_total,
            name: p.name,
            vendor: p.vendor,
            all,
        };
        self.last_read = Instant::now();
        self.cached = Some(g.clone());
        Some(g)
    }
}

/// NVML'den GPU cekirdek sicakligi. Adaptor adi NVML adiyla eslesir; tek NVIDIA
/// adaptoru varsa isim farkli olsa da ilk cihaz dogrudur.
fn nvml_temp(nvml: Option<&Nvml>, name: &str, nvidia_count: usize) -> Option<f64> {
    let nvml = nvml?;
    let count = nvml.device_count().ok()?;
    let mut first: Option<f64> = None;

    for i in 0..count {
        let Ok(dev) = nvml.device_by_index(i) else { continue };
        let dev_name = dev.name().unwrap_or_default();
        let temp = dev
            .temperature(TemperatureSensor::Gpu)
            .ok()
            .map(|t| t as f64);
        if names_match(&dev_name, name) {
            return temp;
        }
        if first.is_none() {
            first = temp;
        }
    }

    if nvidia_count == 1 {
        first
    } else {
        None
    }
}

fn vendor_rank(vendor: &str) -> u8 {
    match vendor {
        "nvidia" | "amd" => 2,
        "intel" => 1,
        _ => 0,
    }
}

fn vendor_of(vendor_id: u32) -> &'static str {
    match vendor_id {
        0x10DE => "nvidia",
        0x1002 => "amd",
        0x8086 => "intel",
        _ => "other",
    }
}

/// `NVIDIA GeForce RTX 5060 Laptop GPU` ~ `NVIDIA GeForce RTX 5060 Laptop GPU`
/// (NVML bazen `(R)`/fazladan bosluk ekler).
fn names_match(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.to_lowercase()
            .replace("(r)", "")
            .replace("(tm)", "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (a, b) = (norm(a), norm(b));
    !a.is_empty() && !b.is_empty() && (a == b || a.contains(&b) || b.contains(&a))
}

fn enumerate_adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    unsafe {
        let factory: IDXGIFactory1 = match CreateDXGIFactory1() {
            Ok(f) => f,
            Err(_) => return out,
        };

        let mut index = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            index += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let name = String::from_utf16_lossy(&desc.Description)
                .trim_end_matches('\0')
                .trim()
                .to_string();
            if name.is_empty() {
                continue;
            }
            let (vram_used, vram_total) = vram_of(&adapter, desc.DedicatedVideoMemory);
            let luid = (desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart);
            // Ayni LUID iki kez gelirse ikincisi kesin kopyadir.
            if out.iter().any(|a: &Adapter| a.luid == luid) {
                continue;
            }
            out.push(Adapter {
                name,
                vendor: vendor_of(desc.VendorId),
                luid,
                device: (desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision),
                vram_used,
                vram_total,
            });
        }
    }
    out
}

/// DXGI ayni fiziksel adaptoru **farkli LUID'lerle** iki kez dondurebiliyor
/// (olculdu: `Intel(R) UHD Graphics`, VendorId/DeviceId/SubSysId/Revision ve
/// DedicatedVideoMemory ayni, LUID 0x115D1 vs 0x1DED6). Ikinci kopyanin PDH'de
/// hic motor sayaci yok: karede `pct: 0` + `vram: 0` olarak gorunuyor, kareyi
/// ~103 B buyutuyor ve viewer'da yanlis "3 GPU" yaziyordu.
///
/// Kural: cihaz kimligi ayni olan baska bir adaptor PDH'de sayacliyken bu
/// adaptorun hic sayaci yoksa hayalet kopyadir. Iki **gercek** kart (SLI/CrossFire,
/// ayni model) ikisi de sayacli oldugu icin korunur; PDH hic okunamadiysa
/// (`loads` bos) hicbir sey atilmaz.
fn is_phantom(adapters: &[Adapter], i: usize, loads: &HashMap<(u32, u32), f64>) -> bool {
    if loads.is_empty() || loads.contains_key(&adapters[i].luid) {
        return false;
    }
    adapters.iter().enumerate().any(|(j, b)| {
        j != i && b.device == adapters[i].device && loads.contains_key(&b.luid)
    })
}

/// DXGI LOCAL segment: `CurrentUsage` / `Budget` (bayt -> GB). Okunamazsa `(None, None)`.
/// `CurrentUsage` yalniz bu surecin kullanimidir; sistem geneli deger PDH'den gelir.
fn vram_of(adapter: &IDXGIAdapter1, dedicated: usize) -> (Option<f64>, Option<f64>) {
    let dedicated_total = if dedicated > 0 {
        Some(round1(dedicated as f64 / GIB))
    } else {
        None
    };
    unsafe {
        let Ok(a3) = adapter.cast::<IDXGIAdapter3>() else {
            return (None, dedicated_total);
        };
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        if a3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).is_err() {
            return (None, dedicated_total);
        }
        let used = round1(info.CurrentUsage as f64 / GIB);
        let total = if info.Budget > 0 {
            Some(round1(info.Budget as f64 / GIB))
        } else {
            dedicated_total
        };
        (Some(used), total)
    }
}

/// PDH ornek adindan LUID'i cikarir: `pid_1_luid_0x00000000_0x0000ABCD_phys_0_...`
fn parse_luid(instance: &str) -> Option<(u32, u32)> {
    let mut it = instance.split('_');
    while let Some(tok) = it.next() {
        if tok.eq_ignore_ascii_case("luid") {
            let high = hex32(it.next()?)?;
            let low = hex32(it.next()?)?;
            return Some((high, low));
        }
    }
    None
}

fn hex32(s: &str) -> Option<u32> {
    let s = s.trim();
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    u32::from_str_radix(s, 16).ok()
}

struct PdhQuery {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl PdhQuery {
    fn open(path: PCWSTR) -> Option<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut counter = PDH_HCOUNTER::default();
            let rc = PdhAddEnglishCounterW(query, path, 0, &mut counter);
            if rc != 0 {
                if std::env::var_os("SYSDASH_TRACE").is_some() {
                    eprintln!("gpu pdh add failed rc=0x{rc:08X} path={:?}", path.to_string());
                }
                let _ = PdhCloseQuery(query);
                return None;
            }
            // Yuzde sayaci iki ornek arasindaki farki kullanir: ilk ornek simdi.
            let _ = PdhCollectQueryData(query);
            Some(Self { query, counter })
        }
    }

    fn collect(&self) {
        unsafe {
            let _ = PdhCollectQueryData(self.query);
        }
    }

    /// Ikinci ornegi alir, LUID basina toplanmis yuzdeyi doner.
    fn sample(&self) -> Option<HashMap<(u32, u32), f64>> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }

            let mut size: u32 = 0;
            let mut count: u32 = 0;
            let rc = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                None,
            );
            if rc != PDH_MORE_DATA && rc != 0 {
                return None;
            }
            if size == 0 || count == 0 {
                return Some(HashMap::new());
            }

            // PDH_FMT_COUNTERVALUE_ITEM_W 8 bayt hizali: u64 tampon kullanilir.
            let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8)];
            let rc = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                Some(buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W),
            );
            if rc != 0 {
                return None;
            }

            let items = std::slice::from_raw_parts(
                buf.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W,
                count as usize,
            );
            let trace = std::env::var_os("SYSDASH_TRACE").is_some();
            let mut out: HashMap<(u32, u32), f64> = HashMap::new();

            for item in items {
                if item.FmtValue.CStatus != 0 {
                    continue;
                }
                let name = item.szName.to_string().unwrap_or_default();
                let Some(luid) = parse_luid(&name) else { continue };
                let value = item.FmtValue.Anonymous.doubleValue;
                if !value.is_finite() {
                    continue;
                }
                if trace {
                    eprintln!("gpu pdh {name} = {value:.2}");
                }
                *out.entry(luid).or_insert(0.0) += value;
            }

            Some(out)
        }
    }
}

impl Drop for PdhQuery {
    fn drop(&mut self) {
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// AMD sicakligi — ADL (`atiadlxx.dll`) best-effort.
///
/// DLL yoksa, fonksiyon adi bu ADL surumunde yoksa veya cagri basarisizsa `None`.
/// Yapisal (struct) ADL cagrilari kullanilmaz: yalniz adaptor sayisi + sicaklik
/// sorgulanir, boylece ADL surumleri arasindaki struct layout farklari risk olusturmaz.
mod adl {
    use std::ffi::c_void;

    use windows::core::{s, w};
    use windows::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Memory::{GetProcessHeap, HeapAlloc, HEAP_ZERO_MEMORY};

    type AdlContext = *mut c_void;
    type MallocCb = unsafe extern "system" fn(i32) -> *mut c_void;
    type MainControlCreate = unsafe extern "system" fn(MallocCb, i32, *mut AdlContext) -> i32;
    type NumAdapters = unsafe extern "system" fn(AdlContext, *mut i32) -> i32;
    type TempGet = unsafe extern "system" fn(AdlContext, i32, i32, *mut i32) -> i32;

    const ADL_OK: i32 = 0;

    unsafe extern "system" fn adl_malloc(size: i32) -> *mut c_void {
        if size <= 0 {
            return std::ptr::null_mut();
        }
        match GetProcessHeap() {
            Ok(heap) => HeapAlloc(heap, HEAP_ZERO_MEMORY, size as usize),
            Err(_) => std::ptr::null_mut(),
        }
    }

    pub struct Adl {
        module: HMODULE,
        context: AdlContext,
        num_adapters: NumAdapters,
        temp_get: TempGet,
    }

    impl Adl {
        pub fn load() -> Option<Self> {
            unsafe {
                let module = LoadLibraryW(w!("atiadlxx.dll")).ok()?;

                let create: MainControlCreate =
                    std::mem::transmute(GetProcAddress(module, s!("ADL2_Main_Control_Create"))?);
                let num: NumAdapters = std::mem::transmute(GetProcAddress(
                    module,
                    s!("ADL2_Adapter_NumberOfAdapters_Get"),
                )?);

                // ADL surumleri arasinda sicaklik fonksiyonunun adi degisiyor.
                let mut temp_get: Option<TempGet> = None;
                for name in [
                    s!("ADL2_Adapter_Temperature_Get"),
                    s!("ADL_Adapter_Temperature_Get"),
                    s!("ADL2_Overdrive6_Temperature_Get"),
                ] {
                    if let Some(p) = GetProcAddress(module, name) {
                        temp_get = Some(std::mem::transmute(p));
                        break;
                    }
                }
                let temp_get = match temp_get {
                    Some(t) => t,
                    None => {
                        let _ = FreeLibrary(module);
                        return None;
                    }
                };

                let mut context: AdlContext = std::ptr::null_mut();
                if create(adl_malloc, 1, &mut context) != ADL_OK || context.is_null() {
                    let _ = FreeLibrary(module);
                    return None;
                }

                Some(Self {
                    module,
                    context,
                    num_adapters: num,
                    temp_get,
                })
            }
        }

        /// Bagli AMD adaptorlerinin en yuksek gecerli sicakligi (°C).
        pub fn temperature(&self) -> Option<f64> {
            unsafe {
                let mut count: i32 = 0;
                if (self.num_adapters)(self.context, &mut count) != ADL_OK || count <= 0 {
                    return None;
                }
                let mut best: Option<f64> = None;
                for i in 0..count.min(16) {
                    let mut t: i32 = 0;
                    if (self.temp_get)(self.context, i, 0, &mut t) != ADL_OK {
                        continue;
                    }
                    let t = t as f64;
                    if (1.0..=125.0).contains(&t) {
                        best = Some(best.map_or(t, |b: f64| b.max(t)));
                    }
                }
                best
            }
        }
    }

    impl Drop for Adl {
        fn drop(&mut self) {
            unsafe {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luid_parse() {
        assert_eq!(
            parse_luid("pid_1234_luid_0x00000000_0x0000ABCD_phys_0_eng_0_engtype_3D"),
            Some((0x0000_0000, 0x0000_ABCD))
        );
        assert_eq!(
            parse_luid("pid_9_luid_0x0000A1B2_0x0000CDEF_phys_1_eng_2_engtype_Copy"),
            Some((0x0000_A1B2, 0x0000_CDEF))
        );
        assert_eq!(parse_luid("pid_1_phys_0_eng_0_engtype_3D"), None);
    }

    #[test]
    fn vendor_map() {
        assert_eq!(vendor_of(0x10DE), "nvidia");
        assert_eq!(vendor_of(0x1002), "amd");
        assert_eq!(vendor_of(0x8086), "intel");
        assert_eq!(vendor_of(0x1414), "other");
    }

    /// Bu makinede DXGI ayni Intel adaptorunu iki kez donduruyordu; LUID'ler
    /// farkli oldugu icin tekillestirme cihaz kimligi + PDH sayaci ile yapilir.
    #[test]
    fn phantom_duplicate_is_dropped() {
        let mk = |luid: u32| Adapter {
            name: "Intel(R) UHD Graphics".to_string(),
            vendor: "intel",
            luid: (0, luid),
            device: (0x8086, 0x4688, 0x1350_1558, 12),
            vram_used: None,
            vram_total: None,
        };
        let adapters = vec![mk(0x115D1), mk(0x1DED6)];
        let mut loads = HashMap::new();
        loads.insert((0, 0x115D1), 3.0);
        assert!(!is_phantom(&adapters, 0, &loads), "sayacli adaptor korunmali");
        assert!(is_phantom(&adapters, 1, &loads), "sayacsiz kopya atilmali");

        // Iki gercek kart (ayni model, SLI): ikisi de sayacli -> ikisi de kalir.
        loads.insert((0, 0x1DED6), 1.0);
        assert!(!is_phantom(&adapters, 1, &loads));

        // PDH okunamadi: hicbir sey atilmaz.
        assert!(!is_phantom(&adapters, 1, &HashMap::new()));

        // Farkli cihaz kimligi (NVIDIA): kopya degil.
        let nvidia = Adapter {
            name: "NVIDIA GeForce RTX 5060 Laptop GPU".to_string(),
            vendor: "nvidia",
            luid: (0, 0x12568),
            device: (0x10DE, 0x2D19, 0x1360_1558, 161),
            vram_used: None,
            vram_total: None,
        };
        let mixed = vec![mk(0x115D1), nvidia];
        let mut loads = HashMap::new();
        loads.insert((0, 0x115D1), 3.0);
        assert!(!is_phantom(&mixed, 1, &loads));
    }

    /// Gercek makinede `enumerate_adapters` ayni LUID'i iki kez dondurmemeli.
    #[test]
    fn adapters_have_unique_luid() {
        let adapters = enumerate_adapters();
        for a in &adapters {
            eprintln!(
                "adapter name={:?} vendor={} luid=0x{:08X}:0x{:08X}",
                a.name, a.vendor, a.luid.0, a.luid.1
            );
        }
        let mut seen = std::collections::HashSet::new();
        for a in &adapters {
            assert!(
                seen.insert(a.luid),
                "ayni LUID iki kez: {:?} 0x{:08X}:0x{:08X}",
                a.name,
                a.luid.0,
                a.luid.1
            );
        }
    }

    #[test]
    fn name_match() {
        assert!(names_match(
            "NVIDIA GeForce RTX 5060 Laptop GPU",
            "NVIDIA GeForce RTX 5060 Laptop GPU"
        ));
        assert!(names_match("NVIDIA GeForce RTX 5060 Laptop GPU", "GeForce RTX 5060 Laptop GPU"));
        assert!(!names_match("NVIDIA GeForce RTX 5060 Laptop GPU", "Intel(R) UHD Graphics"));
    }
}
