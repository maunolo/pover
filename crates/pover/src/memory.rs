//! Debug builds only: the memory side of the benchmark (`bench/run.ps1`, `bench/memory.py`).
//!
//! - A counting allocator: the heap Rust code holds now and at most, by every thread of this process.
//! - Process counters: working set and private bytes of this Pover and of the Path of Building workers it started.
//! - [`Tracker`]: sampled while a scenario settles, written as `<dir>/<name>.mem.json` beside the screenshots.
//! - [`checkpoint`]: the heap at a named point of start-up (logged), to see what each part costs.

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);

/// The system allocator, counting.
pub struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            grew(layout.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            grew(layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            if new_size >= layout.size() {
                grew(new_size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        p
    }
}

fn grew(by: usize) {
    ALLOCS.fetch_add(1, Ordering::Relaxed);
    let now = LIVE.fetch_add(by, Ordering::Relaxed) + by;
    PEAK.fetch_max(now, Ordering::Relaxed);
}

/// Heap held by Rust code now, and at most so far (bytes).
pub fn heap() -> (usize, usize) {
    (LIVE.load(Ordering::Relaxed), PEAK.load(Ordering::Relaxed))
}

/// Logs the heap at a named point, with what it grew by since the last checkpoint.
pub fn checkpoint(what: &str) {
    static LAST: AtomicUsize = AtomicUsize::new(0);
    let (live, _) = heap();
    let before = LAST.swap(live, Ordering::Relaxed);
    let me = own();
    log::info!(
        "memory: {what}: heap {:.1} MB ({:+.1} MB), private {:.1} MB, working set {:.1} MB",
        mb(live),
        mb(live) - mb(before),
        mb(me.private as usize),
        mb(me.working_set as usize)
    );
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / 1_048_576.0
}

#[derive(Clone, Copy, Default, serde::Serialize)]
pub struct Counters {
    pub working_set: u64,
    pub peak_working_set: u64,
    pub private: u64,
}

fn counters(process: HANDLE) -> Option<Counters> {
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    unsafe { GetProcessMemoryInfo(process, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size) }.ok()?;
    Some(Counters {
        working_set: c.WorkingSetSize as u64,
        peak_working_set: c.PeakWorkingSetSize as u64,
        private: c.PrivateUsage as u64,
    })
}

/// This process's counters.
pub fn own() -> Counters {
    counters(unsafe { GetCurrentProcess() }).unwrap_or_default()
}

/// The counters of every process this one started (Path of Building workers), by process id.
pub fn children() -> Vec<(u32, Counters)> {
    let me = unsafe { GetCurrentProcessId() };
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut list = Vec::new();
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while ok {
        if entry.th32ParentProcessID == me
            && let Ok(h) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) }
        {
            if let Some(c) = counters(h) {
                list.push((entry.th32ProcessID, c));
            }
            let _ = unsafe { CloseHandle(h) };
        }
        ok = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
    }
    let _ = unsafe { CloseHandle(snap) };
    list
}

/// Samples taken while a scenario runs: the most each part held at once.
#[derive(Default)]
pub struct Tracker {
    samples: usize,
    max_private_total: u64,
    /// Highest private bytes seen per worker (they may quit before the end).
    workers: std::collections::BTreeMap<u32, Counters>,
}

impl Tracker {
    pub fn sample(&mut self) {
        self.samples += 1;
        let me = own();
        let kids = children();
        let total = me.private + kids.iter().map(|(_, c)| c.private).sum::<u64>();
        self.max_private_total = self.max_private_total.max(total);
        for (pid, c) in kids {
            let e = self.workers.entry(pid).or_default();
            e.private = e.private.max(c.private);
            e.working_set = e.working_set.max(c.working_set);
            e.peak_working_set = e.peak_working_set.max(c.peak_working_set);
        }
    }

    /// Writes `<dir>/<name>.mem.json` and logs a line.
    pub fn save(mut self, dir: &Path, name: &str) {
        self.sample();
        let me = own();
        let (live, peak) = heap();
        let kids_now = children();
        let report = serde_json::json!({
            "heap_live": live,
            "heap_peak": peak,
            "allocations": ALLOCS.load(Ordering::Relaxed),
            "pover": me,
            "workers_now": kids_now.len(),
            "workers": self.workers.values().collect::<Vec<_>>(),
            "private_total_now": me.private + kids_now.iter().map(|(_, c)| c.private).sum::<u64>(),
            "private_total_max": self.max_private_total,
            "samples": self.samples,
        });
        log::info!(
            "memory: heap {:.1} MB (peak {:.1}), private {:.1} MB, working set {:.1} MB (peak {:.1}), {} worker(s), all private at most {:.1} MB",
            mb(live),
            mb(peak),
            mb(me.private as usize),
            mb(me.working_set as usize),
            mb(me.peak_working_set as usize),
            self.workers.len(),
            mb(self.max_private_total as usize),
        );
        let _ = std::fs::write(dir.join(format!("{name}.mem.json")), report.to_string());
    }
}
