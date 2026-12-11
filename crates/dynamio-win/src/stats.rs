//! CPU and memory usage straight from kernel32 (no extra crates, ~zero overhead).

use dynamio_core::SystemStats;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Default)]
pub struct StatsSampler {
    last: Option<(u64, u64)>, // (idle, total)
}

impl StatsSampler {
    pub fn new() -> Self {
        let mut s = Self::default();
        s.cpu(); // prime so the first real sample has a baseline
        s
    }

    /// CPU usage since the previous call, 0..1.
    pub fn cpu(&mut self) -> f32 {
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
            return 0.0;
        }
        let idle = ft(idle);
        let total = ft(kernel) + ft(user); // kernel time includes idle time
        let usage = match self.last {
            Some((pi, pt)) if total > pt => 1.0 - (idle - pi) as f32 / (total - pt) as f32,
            _ => 0.0,
        };
        self.last = Some((idle, total));
        usage.clamp(0.0, 1.0)
    }

    pub fn sample(&mut self) -> SystemStats {
        let (mem_used, mem_total) = memory();
        SystemStats { cpu: self.cpu(), mem_used, mem_total }
    }
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

/// (used, total) physical memory in bytes.
pub fn memory() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_err() {
        return (0, 0);
    }
    (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys)
}
