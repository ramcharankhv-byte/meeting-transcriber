//! What this program costs to run.

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// Returns the CPU seconds used by this process so far, added up over all cores.
pub fn cpu_seconds() -> f64 {
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [created, exited, kernel, user] = &mut t;
    // SAFETY: all four pointers are valid for writing.
    unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) };
    let ticks = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64;
    (ticks(kernel) + ticks(user)) / 1e7
}

/// Returns the most RAM this process has used, in MB.
pub fn peak_ram_mb() -> f64 {
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: an all-zero struct is valid, and `size` tells Windows how much it may write.
    let mut m: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size) };
    m.PeakWorkingSetSize as f64 / 1048576.0
}
