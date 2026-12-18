//! Sensorler: CPU, RAM, ag, disk, uptime. Hepsi `sysinfo` + tek WMI cagrisi (CPU sicakligi).
//!
//! Teshis: `SYSDASH_TRACE=1` ortam degiskeni her karede parca surelerini stderr'e yazar.

pub mod cpu_temp;
pub mod gpu;

use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use sysinfo::{Disks, Networks, System};

use crate::frame::{Cpu, Disk, Frame, Net, Ram};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
/// 2 GB altindaki bolumler atlanir.
const MIN_DISK_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const PING_TIMEOUT: Duration = Duration::from_secs(3);

pub struct Sensors {
    sys: System,
    networks: Networks,
    disks: Disks,
    gpu: gpu::GpuSensor,
    last_net: Instant,
    /// Son hesaplanan ag karesi (1,5 sn icinde tekrar sorulursa bu doner).
    cached_net: Option<Net>,
    /// Ping 10 sn'de bir olculur: her karede TCP baglantisi acmak pahali.
    last_ping: Instant,
    cached_ping: Option<u64>,
    /// WMI CPU sicakligi 5 sn'de bir okunur (her karede VARIANT/String ayirmasi).
    last_temp: Instant,
    cached_temp: Option<f64>,
    /// Disk listesi 10 sn'de bir tazelenir.
    last_disks: Instant,
    ping_target: SocketAddr,
    host: String,
}

impl Sensors {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();

        let mut networks = Networks::new_with_refreshed_list();
        networks.refresh(true);

        let disks = Disks::new_with_refreshed_list();

        Self {
            sys,
            networks,
            disks,
            gpu: gpu::GpuSensor::new(),
            last_net: Instant::now(),
            cached_net: None,
            last_ping: Instant::now() - Duration::from_secs(60),
            cached_ping: None,
            last_temp: Instant::now() - Duration::from_secs(60),
            cached_temp: None,
            last_disks: Instant::now() - Duration::from_secs(60),
            ping_target: "1.1.1.1:443"
                .parse()
                .unwrap_or_else(|_| SocketAddr::from(([1, 1, 1, 1], 443))),
            host: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".to_string()),
        }
    }

    /// CPU yuzdesi icin ilk olcumden sonra en az ~200 ms gecmeli.
    pub fn warm_up(&mut self, dur: Duration) {
        std::thread::sleep(dur);
        self.sys.refresh_cpu_usage();
        self.networks.refresh(true);
        self.gpu.warm_up();
        self.last_net = Instant::now();
    }

    pub fn frame(&mut self) -> Frame {
        let t0 = std::time::Instant::now();
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        let t1 = std::time::Instant::now();
        self.networks.refresh(true);
        let t2 = std::time::Instant::now();
        // Disk listesi 10 sn'de bir: her karede tazelemek bosuna is.
        if self.last_disks.elapsed() >= Duration::from_secs(10) {
            self.disks.refresh(true);
            self.last_disks = Instant::now();
        }
        let t3 = std::time::Instant::now();

        let cpu = self.cpu();
        let t4 = std::time::Instant::now();
        let ram = self.ram();
        let net = self.net();
        let t5 = std::time::Instant::now();
        let disks = self.disks();
        let t6 = std::time::Instant::now();
        let gpu = self.gpu.read();
        let t7 = std::time::Instant::now();
        if std::env::var_os("SYSDASH_TRACE").is_some() {
            eprintln!(
                "trace cpu={:?} net={:?} disks={:?} cpu_temp={:?} net+ping={:?} disks_build={:?} gpu={:?}",
                t1 - t0,
                t2 - t1,
                t3 - t2,
                t4 - t3,
                t5 - t4,
                t6 - t5,
                t7 - t6
            );
        }

        Frame {
            v: 2,
            ts: crate::config::now_unix(),
            host: self.host.clone(),
            cpu,
            gpu,
            ram,
            net,
            disks,
            uptime_sec: System::uptime(),
        }
    }

    fn cpu(&mut self) -> Cpu {
        let pct = self.sys.global_cpu_usage() as f64;
        let name = self
            .sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .unwrap_or_default();
        // WMI sorgusu pahali (~1 ms + her hucre icin ayirma): 5 sn'de bir.
        if self.last_temp.elapsed() >= Duration::from_secs(5) {
            self.cached_temp = cpu_temp::read();
            self.last_temp = Instant::now();
        }
        Cpu {
            pct: round1(pct.clamp(0.0, 100.0)),
            temp: self.cached_temp,
            name,
        }
    }

    fn ram(&self) -> Ram {
        let total = self.sys.total_memory() as f64;
        let used = self.sys.used_memory() as f64;
        let pct = if total > 0.0 { used / total * 100.0 } else { 0.0 };
        Ram {
            used: round1(used / GIB),
            total: round1(total / GIB),
            pct: round1(pct.clamp(0.0, 100.0)),
        }
    }

    fn net(&mut self) -> Net {
        // Ag sayaclari 1,5 sn'de bir tazelenir; arada son deger doner.
        if self.last_net.elapsed() < Duration::from_millis(1500) {
            if let Some(n) = &self.cached_net {
                return n.clone();
            }
        }
        let elapsed = self.last_net.elapsed().as_secs_f64().max(0.001);
        self.networks.refresh(true);
        self.last_net = Instant::now();

        let mut down_bytes: u64 = 0;
        let mut up_bytes: u64 = 0;
        let mut busiest: (String, u64) = (String::new(), 0);
        let mut fallback: (String, u64) = (String::new(), 0);

        for (name, data) in self.networks.iter() {
            let rx = data.received();
            let tx = data.transmitted();
            down_bytes = down_bytes.saturating_add(rx);
            up_bytes = up_bytes.saturating_add(tx);
            let total = rx.saturating_add(tx);
            if total > busiest.1 {
                busiest = (name.clone(), total);
            }
            // Saniye icinde trafik yoksa toplam sayaclara gore en aktif arayuz.
            let cumulative = data.total_received().saturating_add(data.total_transmitted());
            if cumulative > fallback.1 {
                fallback = (name.clone(), cumulative);
            }
        }

        let iface = if busiest.1 > 0 { busiest.0 } else { fallback.0 };

        let down_mbps = down_bytes as f64 * 8.0 / 1_000_000.0 / elapsed;
        let up_mbps = up_bytes as f64 * 8.0 / 1_000_000.0 / elapsed;

        let n = Net {
            down_mbps: round1(down_mbps),
            up_mbps: round1(up_mbps),
            ping_ms: self.ping(),
            iface,
        };
        self.cached_net = Some(n.clone());
        n
    }

    fn ping(&mut self) -> Option<u64> {
        // Her karede TCP baglantisi acmak pahali (11-35 ms): 10 sn'de bir olc.
        if self.last_ping.elapsed() >= Duration::from_secs(10) {
            let start = Instant::now();
            self.cached_ping = match TcpStream::connect_timeout(&self.ping_target, PING_TIMEOUT) {
                Ok(_) => Some(start.elapsed().as_millis() as u64),
                Err(_) => None,
            };
            self.last_ping = Instant::now();
        }
        self.cached_ping
    }

    fn disks(&self) -> Vec<Disk> {
        let mut out = Vec::new();
        for d in self.disks.list() {
            let total = d.total_space();
            if total < MIN_DISK_BYTES {
                continue;
            }
            let avail = d.available_space();
            let used = total.saturating_sub(avail);
            let pct = if total > 0 {
                used as f64 / total as f64 * 100.0
            } else {
                -1.0
            };
            out.push(Disk {
                name: drive_label(d.mount_point()),
                used_gb: round1(used as f64 / GIB),
                total_gb: round1(total as f64 / GIB),
                pct: round1(pct),
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

fn drive_label(mount: &std::path::Path) -> String {
    let s = mount.to_string_lossy().replace('/', "\\");
    let trimmed = s.trim_end_matches('\\');
    if trimmed.is_empty() {
        s
    } else {
        trimmed.to_string()
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
