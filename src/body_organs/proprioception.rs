//! Organ 1: `proprioception.rs` — Self-Awareness, Hardware Introspection, Privilege Horizon
//! & Adaptive Homeostasis Governor for `Vivy-R`.

use std::path::Path;
use std::time::Instant;

use super::reflex_math::{vivy_core_500m_n_thread_think, vivy_soul_run_equilibrium_loop, VIVY_SOUL_OK};

use super::weights_loader::{load_neural_organ_inventory, NeuralOrganInventory};

#[derive(Debug, Clone)]
pub struct CpuFeatures {
    pub brand: String,
    pub arch: &'static str,
    pub logical_cores: usize,
    pub avx2: bool,
    pub avx512f: bool,
    pub avx512vnni: bool,
    pub fma: bool,
    pub bmi2: bool,
    pub sse42: bool,
}

#[derive(Debug, Clone)]
pub struct MemoryAndDiskStatus {
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub memory_load_percent: u32,
    pub disk_total_gb: f64,
    pub disk_free_gb: f64,
    pub vivy_self_rss_mb: f64,
    pub vivy_peak_rss_mb: f64,
}

#[derive(Debug, Clone)]
pub struct PrivilegeProfile {
    pub os_name: &'static str,
    pub self_pid: u32,
    pub is_elevated_admin_or_root: bool,
    pub privilege_tier: &'static str,
    pub sensory_horizon: &'static str,
    /// Measured sensory coverage in percent; `None` until a real probe measures it (no assigned label).
    pub sensory_coverage_pct: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct NeuralReflexBenchmark {
    pub equilibrium_loop_latency_us: f64,
    pub n_thread_500m_latency_us: f64,
    pub spectral_orthogonality: f32,
    pub reality_alignment: f32,
    pub sub_millisecond_verified: bool,
}

#[derive(Debug, Clone)]
pub struct HomeostasisPolicy {
    pub mode: &'static str,
    pub pinned_worker_threads: usize,
    pub rss_ceiling_mb: f64,
    pub dreaming_allowed_now: bool,
    pub rationale: String,
}

#[derive(Debug, Clone)]
pub struct ProprioceptionReport {
    pub cpu: CpuFeatures,
    pub memory_disk: MemoryAndDiskStatus,
    pub privilege: PrivilegeProfile,
    pub neural_inventory: NeuralOrganInventory,
    pub reflex_benchmark: NeuralReflexBenchmark,
    pub homeostasis: HomeostasisPolicy,
}

#[cfg(target_arch = "x86_64")]
fn read_x86_cpu_brand() -> String {
    use core::arch::x86_64::__cpuid;
    let max_ext = __cpuid(0x8000_0000).eax;
    if max_ext < 0x8000_0004 {
        return "x86_64 Processor".to_string();
    }
    let mut bytes = [0u8; 48];
    for (idx, leaf) in (0x8000_0002..=0x8000_0004).enumerate() {
        let res = __cpuid(leaf);
        let off = idx * 16;
        bytes[off..off + 4].copy_from_slice(&res.eax.to_le_bytes());
        bytes[off + 4..off + 8].copy_from_slice(&res.ebx.to_le_bytes());
        bytes[off + 8..off + 12].copy_from_slice(&res.ecx.to_le_bytes());
        bytes[off + 12..off + 16].copy_from_slice(&res.edx.to_le_bytes());
    }
    let s = String::from_utf8_lossy(&bytes);
    s.trim_matches(char::from(0)).trim().to_string()
}

#[cfg(not(target_arch = "x86_64"))]
fn read_x86_cpu_brand() -> String {
    std::env::consts::ARCH.to_string()
}

pub fn sense_cpu_features() -> CpuFeatures {
    let logical_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    #[cfg(target_arch = "x86_64")]
    {
        CpuFeatures {
            brand: read_x86_cpu_brand(),
            arch: std::env::consts::ARCH,
            logical_cores,
            avx2: std::is_x86_feature_detected!("avx2"),
            avx512f: std::is_x86_feature_detected!("avx512f"),
            avx512vnni: std::is_x86_feature_detected!("avx512vnni"),
            fma: std::is_x86_feature_detected!("fma"),
            bmi2: std::is_x86_feature_detected!("bmi2"),
            sse42: std::is_x86_feature_detected!("sse4.2"),
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        CpuFeatures {
            brand: read_x86_cpu_brand(),
            arch: std::env::consts::ARCH,
            logical_cores,
            avx2: false,
            avx512f: false,
            avx512vnni: false,
            fma: false,
            bmi2: false,
            sse42: false,
        }
    }
}

#[cfg(target_os = "windows")]
mod win_hw {
    use std::ffi::OsStr;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[repr(C)]
    struct TokenElevation {
        token_is_elevated: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
        fn CloseHandle(h_object: *mut core::ffi::c_void) -> i32;
    }

    #[link(name = "psapi")]
    extern "system" {
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            process_handle: *mut core::ffi::c_void,
            desired_access: u32,
            token_handle: *mut *mut core::ffi::c_void,
        ) -> i32;
        fn GetTokenInformation(
            token_handle: *mut core::ffi::c_void,
            token_information_class: u32,
            token_information: *mut core::ffi::c_void,
            token_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    pub fn query_ram_and_self_rss(workspace_root: &Path) -> (u64, u64, u32, f64, f64, f64, f64) {
        unsafe {
            let mut mem: MemoryStatusEx = zeroed();
            mem.dw_length = size_of::<MemoryStatusEx>() as u32;
            let _ = GlobalMemoryStatusEx(&mut mem);
            let total_mb = mem.ull_total_phys / (1024 * 1024);
            let avail_mb = mem.ull_avail_phys / (1024 * 1024);
            let load_pct = mem.dw_memory_load;

            let mut pmc: ProcessMemoryCounters = zeroed();
            pmc.cb = size_of::<ProcessMemoryCounters>() as u32;
            let _ = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb);
            let rss_mb = (pmc.working_set_size as f64) / (1024.0 * 1024.0);
            let peak_mb = (pmc.peak_working_set_size as f64) / (1024.0 * 1024.0);

            let wide_path: Vec<u16> = OsStr::new(workspace_root)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut free_caller = 0u64;
            let mut total_disk = 0u64;
            let mut total_free = 0u64;
            let _ = GetDiskFreeSpaceExW(
                wide_path.as_ptr(),
                &mut free_caller,
                &mut total_disk,
                &mut total_free,
            );
            let disk_total_gb = (total_disk as f64) / (1024.0 * 1024.0 * 1024.0);
            let disk_free_gb = (total_free as f64) / (1024.0 * 1024.0 * 1024.0);

            (
                total_mb,
                avail_mb,
                load_pct,
                disk_total_gb,
                disk_free_gb,
                rss_mb,
                peak_mb,
            )
        }
    }

    pub fn is_process_elevated() -> bool {
        const TOKEN_QUERY: u32 = 0x0008;
        const TOKEN_ELEVATION_CLASS: u32 = 20;
        unsafe {
            let mut token: *mut core::ffi::c_void = core::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let mut elevation = TokenElevation {
                token_is_elevated: 0,
            };
            let mut ret_len = 0u32;
            let ok = GetTokenInformation(
                token,
                TOKEN_ELEVATION_CLASS,
                &mut elevation as *mut _ as *mut core::ffi::c_void,
                size_of::<TokenElevation>() as u32,
                &mut ret_len,
            );
            let _ = CloseHandle(token);
            ok != 0 && elevation.token_is_elevated != 0
        }
    }
}

pub fn sense_memory_and_disk(workspace_root: &Path) -> MemoryAndDiskStatus {
    #[cfg(target_os = "windows")]
    {
        let (total_mb, avail_mb, load_pct, disk_tot, disk_free, rss_mb, peak_mb) =
            win_hw::query_ram_and_self_rss(workspace_root);
        MemoryAndDiskStatus {
            total_ram_mb: total_mb,
            available_ram_mb: avail_mb,
            memory_load_percent: load_pct,
            disk_total_gb: (disk_tot * 100.0).round() / 100.0,
            disk_free_gb: (disk_free * 100.0).round() / 100.0,
            vivy_self_rss_mb: (rss_mb * 100.0).round() / 100.0,
            vivy_peak_rss_mb: (peak_mb * 100.0).round() / 100.0,
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = workspace_root;
        // Linux reads /proc. Without it the sensor still fails closed (free 0, load 100%) so the
        // governor launches no background work it cannot see the RAM for.
        let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let (total_mb, avail_mb, load_pct) = parse_proc_meminfo(&meminfo).unwrap_or((0, 0, 100));
        MemoryAndDiskStatus {
            total_ram_mb: total_mb,
            available_ram_mb: avail_mb,
            memory_load_percent: load_pct,
            disk_total_gb: 0.0,
            disk_free_gb: 0.0,
            vivy_self_rss_mb: proc_status_kb(&status, "VmRSS:") as f64 / 1024.0,
            vivy_peak_rss_mb: proc_status_kb(&status, "VmHWM:") as f64 / 1024.0,
        }
    }
}

/// `(total_mb, available_mb, load_percent)` from `/proc/meminfo`; `None` without MemTotal or
/// MemAvailable. Page cache counts as available, as the kernel itself reports it.
pub fn parse_proc_meminfo(meminfo: &str) -> Option<(u64, u64, u32)> {
    let total_kb = proc_status_kb(meminfo, "MemTotal:");
    let avail_kb = proc_status_kb(meminfo, "MemAvailable:");
    if total_kb == 0 || !meminfo.contains("MemAvailable:") {
        return None;
    }
    let avail_kb = avail_kb.min(total_kb);
    let load = ((total_kb - avail_kb) * 100 / total_kb) as u32;
    Some((total_kb / 1024, avail_kb / 1024, load))
}

fn proc_status_kb(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

pub fn sense_privilege_profile() -> PrivilegeProfile {
    let self_pid = std::process::id();
    #[cfg(target_os = "windows")]
    let elevated = win_hw::is_process_elevated();
    #[cfg(not(target_os = "windows"))]
    let elevated = false;

    if elevated {
        PrivilegeProfile {
            os_name: std::env::consts::OS,
            self_pid,
            is_elevated_admin_or_root: true,
            privilege_tier: "ELEVATED_ADMIN_ROOT",
            sensory_horizon: "FULL_KERNEL_AND_USERSPACE (ETW/WFP + Extended Socket & Process Table)",
            sensory_coverage_pct: None,
        }
    } else {
        PrivilegeProfile {
            os_name: std::env::consts::OS,
            self_pid,
            is_elevated_admin_or_root: false,
            privilege_tier: "STANDARD_USER_SOVEREIGN",
            sensory_horizon: "USERSPACE_EXTENDED_TELEMETRY (iphlpapi TCP/UDP Owner-PID + Toolhelp32 Process Tree)",
            sensory_coverage_pct: None,
        }
    }
}

pub fn benchmark_neural_reflex(prior_16: &[f32; 16]) -> NeuralReflexBenchmark {
    let mut ctx = *prior_16;
    ctx[0] = 0.75;
    ctx[2] = 0.65;
    ctx[4] = 1.0;
    let psi = [0.92f32, 0.85, 0.65, 0.88, 0.90, 0.94, 0.70, 0.85];

    let mut out_lat = [0.0f32; 16];
    let mut energies = [0.0f32; 8];
    let mut steps = 0u32;
    let mut backtracks = 0u32;
    let mut vm11 = 0.0f32;
    let mut align = 0.0f32;

    let iters = 200u32;
    let t0 = Instant::now();
    for _ in 0..iters {
        let rc = unsafe {
            vivy_soul_run_equilibrium_loop(
                ctx.as_ptr(),
                psi.as_ptr(),
                8,
                out_lat.as_mut_ptr(),
                energies.as_mut_ptr(),
                &mut steps,
                &mut backtracks,
                &mut vm11,
                &mut align,
            )
        };
        debug_assert_eq!(rc, VIVY_SOUL_OK);
    }
    let eq_us = t0.elapsed().as_nanos() as f64 / (iters as f64 * 1000.0);

    let mut stream_latents = [0.0f32; 4 * 16];
    let mut stream_scores = [0.0f32; 4];
    let mut winner = 0u32;
    let mut ortho = 0.0f32;
    let mut cmd_vec = [0.0f32; 16];

    let t1 = Instant::now();
    for _ in 0..iters {
        let rc = unsafe {
            vivy_core_500m_n_thread_think(
                ctx.as_ptr(),
                psi.as_ptr(),
                4,
                6,
                stream_latents.as_mut_ptr(),
                stream_scores.as_mut_ptr(),
                &mut winner,
                &mut ortho,
                cmd_vec.as_mut_ptr(),
            )
        };
        debug_assert_eq!(rc, VIVY_SOUL_OK);
    }
    let nthread_us = t1.elapsed().as_nanos() as f64 / (iters as f64 * 1000.0);

    NeuralReflexBenchmark {
        equilibrium_loop_latency_us: (eq_us * 100.0).round() / 100.0,
        n_thread_500m_latency_us: (nthread_us * 100.0).round() / 100.0,
        spectral_orthogonality: ortho,
        reality_alignment: align,
        sub_millisecond_verified: (eq_us + nthread_us) < 1000.0,
    }
}

pub fn compute_homeostasis_policy(
    cpu: &CpuFeatures,
    mem: &MemoryAndDiskStatus,
) -> HomeostasisPolicy {
    if mem.memory_load_percent >= 88 || mem.available_ram_mb < 1536 {
        HomeostasisPolicy {
            mode: "CONSERVATIVE_LOW_IMPACT",
            pinned_worker_threads: 1,
            rss_ceiling_mb: 12.0,
            dreaming_allowed_now: false,
            rationale: format!(
                "Host RAM load is high ({}% used, {} MB free). Vivy-R self-throttles to 1 thread and defers Dreaming to protect host services.",
                mem.memory_load_percent, mem.available_ram_mb
            ),
        }
    } else if mem.memory_load_percent >= 70 {
        let threads = (cpu.logical_cores / 4).clamp(1, 4);
        HomeostasisPolicy {
            mode: "BALANCED_GUARD",
            pinned_worker_threads: threads,
            rss_ceiling_mb: 15.0,
            dreaming_allowed_now: true,
            rationale: format!(
                "Host RAM load is moderate ({}% used, {} MB free). Vivy-R pins {} worker threads with flat <15MB RSS ceiling.",
                mem.memory_load_percent, mem.available_ram_mb, threads
            ),
        }
    } else {
        let threads = (cpu.logical_cores / 2).clamp(2, 4);
        HomeostasisPolicy {
            mode: "FULL_SOVEREIGN",
            pinned_worker_threads: threads,
            rss_ceiling_mb: 15.0,
            dreaming_allowed_now: true,
            rationale: format!(
                "Host resources abundant ({}% RAM load, {} MB free, AVX2={}). Full 4-Stream N-Thread + Sandbox Replay enabled.",
                mem.memory_load_percent, mem.available_ram_mb, cpu.avx2
            ),
        }
    }
}

pub fn run_full_proprioception(workspace_root: &Path) -> ProprioceptionReport {
    let cpu = sense_cpu_features();
    let neural_inventory = load_neural_organ_inventory(workspace_root);
    let reflex_benchmark = benchmark_neural_reflex(&neural_inventory.stage2_cyber_prior_16);
    let privilege = sense_privilege_profile();
    let memory_disk = sense_memory_and_disk(workspace_root);
    let homeostasis = compute_homeostasis_policy(&cpu, &memory_disk);

    ProprioceptionReport {
        cpu,
        memory_disk,
        privilege,
        neural_inventory,
        reflex_benchmark,
        homeostasis,
    }
}

#[cfg(test)]
mod lean_tests {
    use super::*;

    #[test]
    fn lean_linux_meminfo_counts_page_cache_as_available() {
        let m = "MemTotal:       16000000 kB\nMemFree:         3000000 kB\nMemAvailable:   14000000 kB\n";
        assert_eq!(parse_proc_meminfo(m), Some((15625, 13671, 12)));
        assert_eq!(parse_proc_meminfo("MemTotal: 1 kB\n"), None);
    }
}
