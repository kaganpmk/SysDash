//! Minimal WMI okuyucu (COM uzerinden, harici `wmi` crate'i yok).
//!
//! `init()` bir kez cagrilir; `query()` sonrasinda tekrar tekrar kullanilabilir.
//! Yonetici hakki GEREKMEZ: ROOT\CIMV2 okuma izni normal kullaniciya aciktir.

use std::ffi::c_void;

use windows::core::{BSTR, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VariantClear, VariantToStringAlloc, VARIANT};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemContext, IWbemLocator, IWbemServices, WbemLocator,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};

/// COM'i bu is parcacigi icin baslatir. Birden fazla cagri zararsizdir.
pub fn init() {
    unsafe {
        // RPC_E_CHANGED_MODE (0x80010106) -> zaten farkli modelde baslatilmis, sorun degil.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn connect() -> Result<IWbemServices, String> {
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(WbemLocator): {e}"))?;

        let ns = BSTR::from("ROOT\\CIMV2");
        let empty = BSTR::new();
        let svc: IWbemServices = locator
            .ConnectServer(&ns, &empty, &empty, &empty, 0, &empty, None::<&IWbemContext>)
            .map_err(|e| format!("ConnectServer: {e}"))?;

        CoSetProxyBlanket(
            &svc,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
        .map_err(|e| format!("CoSetProxyBlanket: {e}"))?;

        Ok(svc)
    }
}

/// `SELECT <props> FROM <class>` calistirir; her satir props sirasina gore
/// `Option<String>` tasir (okunamayan alan `None`).
pub fn query(class: &str, props: &[&str]) -> Result<Vec<Vec<Option<String>>>, String> {
    if props.is_empty() {
        return Ok(Vec::new());
    }
    with_service(|svc| unsafe {
        let wql = BSTR::from(format!("SELECT {} FROM {}", props.join(","), class));
        let lang = BSTR::from("WQL");
        let enumerator: IEnumWbemClassObject = svc
            .ExecQuery(
                &lang,
                &wql,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None::<&IWbemContext>,
            )
            .map_err(|e| format!("ExecQuery({class}): {e}"))?;

        let mut rows: Vec<Vec<Option<String>>> = Vec::new();
        let mut slot: [Option<IWbemClassObject>; 1] = [None];

        loop {
            let mut returned: u32 = 0;
            let hr = enumerator.Next(WBEM_INFINITE, &mut slot, &mut returned);
            if hr.is_err() || returned == 0 {
                break;
            }
            let Some(obj) = slot[0].take() else { break };

            let mut row: Vec<Option<String>> = Vec::with_capacity(props.len());
            for prop in props {
                let name = HSTRING::from(*prop);
                let mut var = VARIANT::default();
                let value = match obj.Get(&name, 0, &mut var, None, None) {
                    Ok(()) => variant_to_string(&var),
                    Err(_) => None,
                };
                let _ = VariantClear(&mut var);
                row.push(value);
            }
            rows.push(row);
        }

        Ok(rows)
    })
}

thread_local! {
    /// Baglanti pahali (her saniye yeniden baglanmak hem CPU hem bellek yer).
    /// Tek is parcacikli ajan oldugu icin thread-local onbellek yeterli.
    static SERVICE: std::cell::RefCell<Option<IWbemServices>> = const { std::cell::RefCell::new(None) };
}

fn with_service<T>(f: impl FnOnce(&IWbemServices) -> Result<T, String>) -> Result<T, String> {
    SERVICE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(connect()?);
        }
        match slot.as_ref() {
            Some(svc) => f(svc),
            None => Err("WMI baglantisi kurulamadi".to_string()),
        }
    })
}

/// Tek satirlik sorgunun ilk alanini dondurur.
pub fn query_first(class: &str, prop: &str) -> Option<String> {
    query(class, &[prop])
        .ok()
        .and_then(|rows| rows.into_iter().next())
        .and_then(|row| row.into_iter().next())
        .flatten()
}

unsafe fn variant_to_string(var: &VARIANT) -> Option<String> {
    let pw: PWSTR = VariantToStringAlloc(var).ok()?;
    if pw.is_null() {
        return None;
    }
    let s = pw.to_string().ok()?;
    windows::Win32::System::Com::CoTaskMemFree(Some(pw.0 as *const c_void));
    let s = s.trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_zone_readable() {
        init();
        let rows = query(
            "Win32_PerfFormattedData_Counters_ThermalZoneInformation",
            &["Name", "Temperature"],
        );
        println!("thermal rows = {rows:?}");
        assert!(rows.is_ok(), "sorgu hata verdi: {rows:?}");
    }

    #[test]
    fn processor_id_readable() {
        init();
        let rows = query("Win32_Processor", &["ProcessorId"]);
        println!("processor rows = {rows:?}");
        assert!(rows.is_ok());
    }
}
