//! PROTOCOL.md §3 veri karesi (v=2).

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Cpu {
    /// 0-100
    pub pct: f64,
    /// °C, okunamazsa null
    pub temp: Option<f64>,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuAll {
    pub pct: f64,
    pub temp: Option<f64>,
    #[serde(rename = "vramUsed")]
    pub vram_used: Option<f64>,
    #[serde(rename = "vramTotal")]
    pub vram_total: Option<f64>,
    pub name: String,
    pub vendor: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gpu {
    pub pct: f64,
    pub temp: Option<f64>,
    #[serde(rename = "vramUsed")]
    pub vram_used: Option<f64>,
    #[serde(rename = "vramTotal")]
    pub vram_total: Option<f64>,
    pub name: String,
    pub vendor: String,
    /// Tum adaptorler (PROTOCOL §3 `gpu.all`).
    pub all: Vec<GpuAll>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Ram {
    /// GB
    pub used: f64,
    /// GB
    pub total: f64,
    /// 0-100
    pub pct: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Net {
    #[serde(rename = "downMbps")]
    pub down_mbps: f64,
    #[serde(rename = "upMbps")]
    pub up_mbps: f64,
    #[serde(rename = "pingMs")]
    pub ping_ms: Option<u64>,
    pub iface: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Disk {
    pub name: String,
    #[serde(rename = "usedGb")]
    pub used_gb: f64,
    #[serde(rename = "totalGb")]
    pub total_gb: f64,
    /// 0-100; -1 -> bar cizilmez
    pub pct: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Frame {
    pub v: u8,
    pub ts: u64,
    pub host: String,
    pub cpu: Cpu,
    pub gpu: Option<Gpu>,
    pub ram: Ram,
    pub net: Net,
    pub disks: Vec<Disk>,
    #[serde(rename = "uptimeSec")]
    pub uptime_sec: u64,
}

impl Frame {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }
}
