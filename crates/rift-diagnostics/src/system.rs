//! Processor, memory, GPU and disk measurements.

use std::path::Path;

use rift_core::{Context, Result, Timestamp, now};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};
use windows::core::{HSTRING, PCWSTR, w};

/// Load of the computer and of Rift Studio itself.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SystemLoad {
    /// Percent of all processor cores used by Rift Studio.
    pub cpu_app: f32,
    /// Percent of all processor cores used by every program together.
    pub cpu_total: f32,
    pub memory_app_mb: u32,
    pub memory_free_mb: u32,
    /// Percent of the GPU's 3D engine used by Rift Studio, if Windows reports it.
    pub gpu_render: Option<f32>,
    /// Percent of the GPU's video encoder used by Rift Studio.
    pub gpu_encode: Option<f32>,
}

fn ticks(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// Processor times in 100 ns units: used by the process, idle, and total.
fn cpu_times() -> Option<(u64, u64, u64)> {
    let mut t = [FILETIME::default(); 7];
    let [created, exited, kernel, user, idle, sys_kernel, sys_user] = &mut t;
    // SAFETY: all pointers refer to writable FILETIME values.
    unsafe {
        GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user).ok()?;
        GetSystemTimes(Some(idle), Some(sys_kernel), Some(sys_user)).ok()?;
    }
    // Kernel time includes idle time.
    Some((
        ticks(t[2]) + ticks(t[3]),
        ticks(t[4]),
        ticks(t[5]) + ticks(t[6]),
    ))
}

/// Per-process GPU usage from the Windows performance counters.
struct GpuCounter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    prefix: String,
}

impl GpuCounter {
    fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: `query` is writable. It is closed on drop.
        if unsafe { PdhOpenQueryW(None, 0, &mut query) } != ERROR_SUCCESS.0 {
            return None;
        }
        let mut this = Self {
            query,
            counter: PDH_HCOUNTER::default(),
            prefix: format!("pid_{}_", std::process::id()),
        };
        // SAFETY: the query is open and the path is a terminated literal.
        let ret = unsafe {
            PdhAddEnglishCounterW(
                this.query,
                w!(r"\GPU Engine(*)\Utilization Percentage"),
                0,
                &mut this.counter,
            )
        };
        // The first sample only sets the baseline.
        // SAFETY: the query is open.
        (ret == ERROR_SUCCESS.0).then(|| unsafe { PdhCollectQueryData(this.query) })?;
        Some(this)
    }

    /// Percent used by this process on the 3D and video encode engines.
    fn sample(&self) -> Option<(f32, f32)> {
        // SAFETY: the query is open.
        if unsafe { PdhCollectQueryData(self.query) } != ERROR_SUCCESS.0 {
            return None;
        }
        let (mut bytes, mut count) = (0u32, 0u32);
        // SAFETY: a null buffer asks for the required size.
        let ret = unsafe {
            PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
        };
        if ret != PDH_MORE_DATA || bytes == 0 {
            return None;
        }
        // The buffer holds the items followed by their names. Allocating it as items
        // gives it the alignment that the structure needs.
        let item = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let mut items =
            vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(item)];
        // SAFETY: the buffer has at least `bytes` bytes.
        let ret = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(items.as_mut_ptr()),
            )
        };
        if ret != ERROR_SUCCESS.0 {
            return None;
        }
        let (mut render, mut encode) = (0.0, 0.0);
        for entry in items.iter().take(count as usize) {
            // SAFETY: names point into `items` and are terminated. The value was
            // requested as a double.
            let (name, value) = unsafe {
                (
                    entry.szName.to_string(),
                    entry.FmtValue.Anonymous.doubleValue,
                )
            };
            let Ok(name) = name else { continue };
            if !name.starts_with(&self.prefix) || entry.FmtValue.CStatus != 0 {
                continue;
            }
            if name.ends_with("engtype_3D") {
                render += value;
            } else if name.contains("engtype_VideoEncode") {
                encode += value;
            }
        }
        Some((render.min(100.0) as f32, encode.min(100.0) as f32))
    }
}

impl Drop for GpuCounter {
    fn drop(&mut self) {
        // SAFETY: the query was opened by this value and is closed once.
        unsafe { PdhCloseQuery(self.query) };
    }
}

// SAFETY: PDH query handles may be used from any thread, one at a time. The type is
// not `Sync`, so there is no concurrent access.
unsafe impl Send for GpuCounter {}

/// Measures the load between two calls of [`SystemMonitor::sample`].
pub struct SystemMonitor {
    last: Option<(u64, u64, u64)>,
    gpu: Option<GpuCounter>,
    taken: Timestamp,
}

impl Default for SystemMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemMonitor {
    pub fn new() -> Self {
        Self {
            last: cpu_times(),
            gpu: GpuCounter::open(),
            taken: now(),
        }
    }

    pub fn sample(&mut self) -> SystemLoad {
        let mut load = SystemLoad::default();
        let current = cpu_times();
        if let (Some(a), Some(b)) = (self.last, current) {
            let total = b.2.saturating_sub(a.2) as f64;
            if total > 0.0 {
                let idle = b.1.saturating_sub(a.1) as f64;
                load.cpu_app = (b.0.saturating_sub(a.0) as f64 / total * 100.0) as f32;
                load.cpu_total = ((total - idle) / total * 100.0).clamp(0.0, 100.0) as f32;
            }
        }
        self.last = current;
        self.taken = now();

        let mut mem = PROCESS_MEMORY_COUNTERS::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: the structure is writable and its size is passed along.
        if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut mem, size) }.is_ok() {
            load.memory_app_mb = (mem.WorkingSetSize / (1024 * 1024)) as u32;
        }
        load.memory_free_mb = memory_mb().map_or(0, |(_, free)| free);
        if let Some((render, encode)) = self.gpu.as_ref().and_then(GpuCounter::sample) {
            load.gpu_render = Some(render);
            load.gpu_encode = Some(encode);
        }
        load
    }
}

/// Installed and available memory in megabytes.
fn memory_mb() -> Option<(u32, u32)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is writable and carries its own size.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    let mb = |bytes: u64| (bytes / (1024 * 1024)) as u32;
    Some((mb(status.ullTotalPhys), mb(status.ullAvailPhys)))
}

/// Free space for the current user on the drive that contains `path`, in bytes.
/// Folders that do not exist yet are looked up through their parents.
pub fn free_disk_space(path: &Path) -> Result<u64> {
    let existing = path.ancestors().find(|p| p.is_dir()).unwrap_or(path);
    let mut free = 0u64;
    // SAFETY: the string is terminated and `free` is writable.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(existing.as_os_str()),
            Some(&mut free),
            None,
            None,
        )
    }
    .context("The free disk space could not be determined.")?;
    Ok(free)
}

/// Facts about the computer for the diagnostics report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SystemInfo {
    pub os: String,
    pub cpu: String,
    pub cpu_threads: u32,
    pub memory_mb: u32,
}

fn registry_text(key: PCWSTR, value: PCWSTR) -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut bytes = size_of_val(&buffer) as u32;
    // SAFETY: the buffer is writable and its size in bytes is passed along. The
    // type filter guarantees a terminated string.
    let ret = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let len = buffer.iter().position(|c| *c == 0)?;
    (ret == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buffer[..len]).trim().to_owned())
}

fn registry_number(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut number = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    // SAFETY: the type filter guarantees a 4-byte value for the 4-byte buffer.
    let ret = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut number).cast()),
            Some(&mut bytes),
        )
    };
    (ret == ERROR_SUCCESS).then_some(number)
}

impl SystemInfo {
    pub fn collect() -> Self {
        const VERSION: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        const CPU: PCWSTR = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
        let build = registry_text(VERSION, w!("CurrentBuild")).unwrap_or_default();
        // Windows 11 still calls itself Windows 10 in the registry.
        let name = match build.parse::<u32>() {
            Ok(n) if n >= 22000 => "Windows 11",
            _ => "Windows 10",
        };
        let edition = registry_text(VERSION, w!("EditionID")).unwrap_or_default();
        let release = registry_text(VERSION, w!("DisplayVersion")).unwrap_or_default();
        let revision = registry_number(VERSION, w!("UBR")).unwrap_or(0);
        Self {
            os: format!("{name} {edition} {release} (build {build}.{revision})"),
            cpu: registry_text(CPU, w!("ProcessorNameString")).unwrap_or_default(),
            cpu_threads: std::thread::available_parallelism().map_or(0, |n| n.get() as u32),
            memory_mb: memory_mb().map_or(0, |(total, _)| total),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_busy_thread_shows_up_as_load() {
        let mut monitor = SystemMonitor::new();
        let start = Instant::now();
        let mut n = 0u64;
        while start.elapsed() < Duration::from_millis(300) {
            n = std::hint::black_box(n.wrapping_mul(31).wrapping_add(7));
        }
        let load = monitor.sample();
        assert!(load.cpu_app > 0.5, "{load:?}");
        assert!(load.cpu_app <= 101.0 && load.cpu_total <= 100.0, "{load:?}");
        assert!(load.memory_app_mb > 0 && load.memory_free_mb > 0);
    }

    #[test]
    fn disk_space_works_for_folders_that_do_not_exist_yet() {
        let dir = tempfile::tempdir().unwrap();
        let free = free_disk_space(&dir.path().join("a").join("b")).unwrap();
        assert!(free > 0);
        assert!(free_disk_space(Path::new(r"Q:\nowhere")).is_err() || Path::new(r"Q:\").exists());
    }

    #[test]
    fn system_info_is_filled_in() {
        let info = SystemInfo::collect();
        assert!(info.os.starts_with("Windows 1"), "{info:?}");
        assert!(
            !info.cpu.is_empty() && info.cpu_threads > 0 && info.memory_mb > 500,
            "{info:?}"
        );
    }
}
