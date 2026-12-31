//! AMD Ryzen AI Max+ 395 ("Strix Halo") Hardware & Windows 11 Handheld Platform Tuning.
//!
//! Covers:
//!   1. Multi-CCD L3 cache topology detection (`GetLogicalProcessorInformationEx(RelationCache)`):
//!      On dual-CCD Strix Halo APUs (2× 8-core Zen 5 CCDs, 32 MB L3 each), pins the NPU worker
//!      thread and its 4-thread L1/L3 feature-warping `CpuPool` to the secondary CCD (CCD1) so
//!      CCD0 stays 100% dedicated to the game with zero cross-CCD Infinity Fabric hops.
//!   2. Dynamic High-Refresh Display Detection (`EnumDisplaySettingsW`):
//!      Detects 120 Hz, 144 Hz, 165 Hz (e.g. AYANEO NEXT II 2400×1504 165Hz OLED), and up to
//!      240 Hz docked displays so 2X/3X/4X and A144/A165 modes scale seamlessly beyond 120 FPS.
//!   3. Smart Multi-Adapter DXGI GPU Selection:
//!      Picks the hardware adapter (`Radeon 8060S` or active USB4 eGPU) that actually drives the
//!      primary gaming display rather than blindly assuming Adapter 0 / Output 0.
//!   4. Hardened AMD XDNA 2 `VitisAIExecutionProvider` Discovery & DLL Search Environment:
//!      Includes the `Runtime.disable_residency_controller=false` guard for WinML VitisAI EP 2.x,
//!      transitive DLL search path setup (`WinError 1114` prevention), numeric semantic-version
//!      sorting of WindowsApps packages, and AMD Ryzen AI Software 1.7–1.9 SDK discovery.

use std::path::{Path, PathBuf};

#[cfg(windows)]
use windows::core::{s, w, Interface, PCWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::HWND;
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIDevice1, IDXGIFactory1,
    IDXGIOutput, DXGI_ADAPTER_FLAG_SOFTWARE,
};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS,
    MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
#[cfg(windows)]
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationCache, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetProcessAffinityMask, SetThreadAffinityMask,
};

pub const MODE_MENU_ORDER: [i32; 9] = [0, 1, 5, 6, 2, 3, 4, 7, 8];

pub fn mode_label(mode_idx: i32) -> &'static str {
    match mode_idx {
        0 => "2X",
        1 => "3X",
        5 => "4X",
        6 => "A60",
        2 => "A72",
        3 => "A90",
        4 => "A120",
        7 => "A144",
        8 => "A165",
        _ => "A120",
    }
}

/// Compute target output frame rate from active mode, captured base FPS, and detected monitor Hz.
///
/// - Multiplier modes (`2X`, `3X`, `4X`) scale up to `monitor_hz` (clamped to `[60, 240]` FPS,
///   or `max_fps_override` when `--max-fps` is explicitly specified). On 60 Hz 4K 3D displays
///   (e.g. ZIMO M1) this locks 30->60 Hz cleanly with zero VSync phase drift or DWM frame drops;
///   on 120–165 Hz Strix Halo handheld panels (AYANEO NEXT II, GPD Win 5, OneXFly Apex) it unlocks
///   the full 120–165 FPS output range automatically.
/// - Adaptive target modes (`A60..A165`) lock onto their exact requested output frequency.
pub fn compute_target_output_fps(
    mode_idx: i32,
    base_fps: f64,
    monitor_hz: u32,
    max_fps_override: Option<f64>,
) -> f64 {
    let ceiling = max_fps_override
        .filter(|&v| v >= 30.0)
        .unwrap_or_else(|| (monitor_hz as f64).clamp(60.0, 240.0));
    match mode_idx {
        0 => (base_fps * 2.0).clamp(24.0, ceiling),
        1 => (base_fps * 3.0).clamp(36.0, ceiling),
        5 => (base_fps * 4.0).clamp(48.0, ceiling),
        6 => 60.0,
        2 => 72.0,
        3 => 90.0,
        4 => 120.0,
        7 => 144.0,
        8 => 165.0,
        _ => 120.0,
    }
}

/// Given ordered Group-0 L3 cache affinity masks and the allowed `process_mask`, select an
/// optimal single-CCD mask for the NPU worker and its 4-thread feature-warping pool.
///
/// - Returns `Some(ccd1_mask)` when >= 2 usable L3 domains exist (e.g. Ryzen AI Max+ 395 Strix Halo
///   with 2× 8-core Zen 5 CCDs), keeping NPU glue threads inside a single 32 MB L3 domain on the
///   secondary CCD while leaving CCD0 completely free for game render threads.
/// - Returns `None` on single-CCD APUs (e.g. Z2 Extreme, Ryzen AI 9 HX 370, Max+ 388 / Max 385)
///   so Windows 11 schedules freely across Zen 5 / Zen 5c cores.
pub fn select_npu_ccd_affinity_mask(l3_masks: &[usize], process_mask: usize) -> Option<usize> {
    if process_mask == 0 {
        return None;
    }
    let mut usable: Vec<usize> = Vec::new();
    for &raw in l3_masks {
        let eff = raw & process_mask;
        if eff.count_ones() >= 4 && !usable.contains(&eff) {
            usable.push(eff);
        }
    }
    if usable.len() >= 2 {
        usable.last().copied()
    } else {
        None
    }
}

pub fn parse_env_affinity_override(val: &str) -> Option<Option<usize>> {
    let s = val.trim();
    if s.is_empty() {
        return None;
    }
    if s.eq_ignore_ascii_case("off") || s.eq_ignore_ascii_case("none") || s == "0" {
        return Some(None);
    }
    let hex_clean = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"));
    let parsed = if let Some(h) = hex_clean {
        usize::from_str_radix(h, 16).ok()
    } else {
        s.parse::<usize>().ok()
    };
    parsed.filter(|&m| m != 0).map(Some)
}

#[cfg(windows)]
pub fn discover_l3_cache_masks() -> (Vec<usize>, usize) {
    unsafe {
        let mut proc_mask: usize = 0;
        let mut sys_mask: usize = 0;
        let _ = GetProcessAffinityMask(GetCurrentProcess(), &mut proc_mask, &mut sys_mask);
        if proc_mask == 0 {
            proc_mask = !0usize;
        }

        let mut byte_len: u32 = 0;
        let _ = GetLogicalProcessorInformationEx(RelationCache, None, &mut byte_len);
        if byte_len == 0 {
            return (Vec::new(), proc_mask);
        }

        let mut buf: Vec<u8> = vec![0u8; byte_len as usize];
        let ptr = buf.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX;
        if GetLogicalProcessorInformationEx(RelationCache, Some(ptr), &mut byte_len).is_err() {
            return (Vec::new(), proc_mask);
        }

        let mut l3_masks: Vec<usize> = Vec::new();
        let mut offset = 0usize;
        let total = (byte_len as usize).min(buf.len());
        while offset + std::mem::size_of::<u32>() * 2 <= total {
            let rec = &*(buf.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX);
            let step = rec.Size as usize;
            if step == 0 || offset + step > total {
                break;
            }
            if rec.Relationship == RelationCache {
                let cache = &rec.Anonymous.Cache;
                if cache.Level == 3 {
                    let ga = cache.Anonymous.GroupMask;
                    if ga.Group == 0 && ga.Mask != 0 && !l3_masks.contains(&ga.Mask) {
                        l3_masks.push(ga.Mask);
                    }
                }
            }
            offset += step;
        }
        (l3_masks, proc_mask)
    }
}

#[cfg(windows)]
pub fn resolve_npu_worker_affinity() -> (Option<usize>, String) {
    let (l3_masks, proc_mask) = discover_l3_cache_masks();
    if let Ok(ov) = std::env::var("ALLY_FG_CPU_AFFINITY") {
        if let Some(choice) = parse_env_affinity_override(&ov) {
            let eff = choice.map(|m| m & proc_mask).filter(|&m| m != 0);
            return (
                eff,
                format!("env override ALLY_FG_CPU_AFFINITY='{ov}' -> {eff:#x?}"),
            );
        }
    }
    let chosen = select_npu_ccd_affinity_mask(&l3_masks, proc_mask);
    let summary = if let Some(mask) = chosen {
        format!(
            "Detected {} L3 CCD domains (multi-CCD Strix Halo) -> pinning NPU + 4-thread warp pool to secondary CCD (mask={mask:#010x})",
            l3_masks.len()
        )
    } else {
        format!(
            "Detected {} L3 domain(s) (proc_mask={proc_mask:#010x}) -> using OS scheduler default",
            l3_masks.len()
        )
    };
    (chosen, summary)
}

#[cfg(windows)]
pub fn pin_current_thread(mask: usize) -> bool {
    if mask == 0 {
        return false;
    }
    unsafe { SetThreadAffinityMask(GetCurrentThread(), mask) != 0 }
}

#[cfg(windows)]
pub fn query_monitor_refresh_hz(hwnd: HWND) -> u32 {
    unsafe {
        let mut dm = DEVMODEW::default();
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;

        if !hwnd.0.is_null() {
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if !hmon.0.is_null() {
                let mut miex = MONITORINFOEXW::default();
                miex.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
                if GetMonitorInfoW(hmon, &mut miex as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool()
                    && EnumDisplaySettingsW(
                        PCWSTR(miex.szDevice.as_ptr()),
                        ENUM_CURRENT_SETTINGS,
                        &mut dm,
                    )
                    .as_bool()
                    && (48..=500).contains(&dm.dmDisplayFrequency)
                {
                    return dm.dmDisplayFrequency;
                }
            }
        }

        if EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool()
            && (48..=500).contains(&dm.dmDisplayFrequency)
        {
            return dm.dmDisplayFrequency;
        }
        120
    }
}

#[cfg(windows)]
pub struct DxgiDeviceBundle {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub adapter: IDXGIAdapter,
    pub output_index: u32,
    pub adapter_name: String,
    pub desktop_x: i32,
    pub desktop_y: i32,
    pub width: u32,
    pub height: u32,
}

/// Create a multithread-safe D3D11 device (required for `Direct3D11CaptureFramePool::CreateFreeThreaded`)
/// bound to the hardware DXGI adapter that owns the primary display (`Radeon 8060S` or active eGPU).
#[cfg(windows)]
pub fn create_primary_d3d11_device() -> DxgiDeviceBundle {
    unsafe {
        let mut selected: Option<(IDXGIAdapter1, u32, String, i32, i32, u32, u32)> = None;
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut ai = 0u32;
            while let Ok(adp) = factory.EnumAdapters1(ai) {
                ai += 1;
                let Ok(ad_desc) = adp.GetDesc1() else { continue };
                if (ad_desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 {
                    continue;
                }
                let end = ad_desc
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(ad_desc.Description.len());
                let name = String::from_utf16_lossy(&ad_desc.Description[..end]);

                let mut oi = 0u32;
                while let Ok(out) = adp.EnumOutputs(oi) {
                    let cur_oi = oi;
                    oi += 1;
                    let Ok(od) = out.GetDesc() else { continue };
                    let left = od.DesktopCoordinates.left;
                    let top = od.DesktopCoordinates.top;
                    let w = od.DesktopCoordinates.right - left;
                    let h = od.DesktopCoordinates.bottom - top;
                    if w <= 0 || h <= 0 {
                        continue;
                    }
                    let is_primary_origin = left == 0 && top == 0;
                    if selected.is_none() || is_primary_origin {
                        selected = Some((adp.clone(), cur_oi, name.clone(), left, top, w as u32, h as u32));
                        if is_primary_origin {
                            break;
                        }
                    }
                }
                if selected
                    .as_ref()
                    .map(|s| s.3 == 0 && s.4 == 0)
                    .unwrap_or(false)
                {
                    break;
                }
            }
        }

        let fl = [D3D_FEATURE_LEVEL_11_0];
        // IMPORTANT: omit D3D11_CREATE_DEVICE_SINGLETHREADED so WinRT WGC FreeThreaded frame pool
        // worker threads and the main render loop can safely access the ID3D11Device concurrently!
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;

        if let Some((adp1, out_idx, name, dx, dy, w, h)) = selected {
            let adp_base: IDXGIAdapter = adp1.cast().unwrap();
            let mut dev = None;
            let mut ctx = None;
            if D3D11CreateDevice(
                Some(&adp_base),
                D3D_DRIVER_TYPE_UNKNOWN,
                None,
                flags,
                Some(&fl),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
            .is_ok()
            {
                let dev = dev.unwrap();
                let ctx = ctx.unwrap();
                if let Ok(mt) = dev.cast::<ID3D11Multithread>() {
                    let _ = mt.SetMultithreadProtected(true);
                }
                let dxgi_dev: IDXGIDevice = dev.cast().unwrap();
                let _ = dxgi_dev.SetGPUThreadPriority(0);
                if let Ok(dxgi_dev1) = dev.cast::<IDXGIDevice1>() {
                    let _ = dxgi_dev1.SetMaximumFrameLatency(1);
                }
                return DxgiDeviceBundle {
                    device: dev,
                    ctx,
                    adapter: adp_base,
                    output_index: out_idx,
                    adapter_name: name,
                    desktop_x: dx,
                    desktop_y: dy,
                    width: w,
                    height: h,
                };
            }
        }

        // Headless / fallback path
        let mut dev = None;
        let mut ctx = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            None,
            flags,
            Some(&fl),
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            Some(&mut ctx),
        )
        .expect("D3D11CreateDevice failed");
        let dev = dev.unwrap();
        let ctx = ctx.unwrap();
        if let Ok(mt) = dev.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
        let dxgi_dev: IDXGIDevice = dev.cast().unwrap();
        let _ = dxgi_dev.SetGPUThreadPriority(0);
        if let Ok(dxgi_dev1) = dev.cast::<IDXGIDevice1>() {
            let _ = dxgi_dev1.SetMaximumFrameLatency(1);
        }
        let adapter: IDXGIAdapter = dxgi_dev.GetAdapter().unwrap();
        let (dx, dy, w, h) = adapter
            .EnumOutputs(0)
            .ok()
            .and_then(|o: IDXGIOutput| o.GetDesc().ok())
            .map(|d| {
                let l = d.DesktopCoordinates.left;
                let t = d.DesktopCoordinates.top;
                let rw = (d.DesktopCoordinates.right - l).max(1280) as u32;
                let rh = (d.DesktopCoordinates.bottom - t).max(720) as u32;
                (l, t, rw, rh)
            })
            .unwrap_or((0, 0, 1920, 1080));

        DxgiDeviceBundle {
            device: dev,
            ctx,
            adapter,
            output_index: 0,
            adapter_name: "Default Hardware Adapter".to_string(),
            desktop_x: dx,
            desktop_y: dy,
            width: w,
            height: h,
        }
    }
}

pub fn is_vitis_ep_pkg_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("winml.amd.npu") || lower.contains("vitisai")
}

/// Extract numeric version tuple from a WindowsApps package folder name such as
/// `Microsoft.WinML.AMD.NPU.EP.Framework.2_2.1000.105.0_x64__8wekyb3d8bbwe` so semantic
/// version sorting (`105 > 81`) works reliably instead of ASCII string order (`'1' < '8'`).
pub fn parse_pkg_version_tuple(pkg_folder_name: &str) -> [u32; 4] {
    for part in pkg_folder_name.split('_') {
        let mut nums = [0u32; 4];
        let mut count = 0usize;
        let mut all_num = !part.is_empty() && part.contains('.');
        if !all_num {
            continue;
        }
        for seg in part.split('.') {
            if let Ok(v) = seg.parse::<u32>() {
                if count < 4 {
                    nums[count] = v;
                }
                count += 1;
            } else {
                all_num = false;
                break;
            }
        }
        if all_num && count >= 2 {
            return nums;
        }
    }
    [0, 0, 0, 0]
}

pub fn find_vitis_dll_in_dir(dir: &Path) -> Option<PathBuf> {
    let candidates = [
        dir.join(r"ExecutionProvider\onnxruntime_vitisai_ep.dll"),
        dir.join(r"ExecutionProvider\onnxruntime_providers_vitisai.dll"),
        dir.join("onnxruntime_vitisai_ep.dll"),
        dir.join("onnxruntime_providers_vitisai.dll"),
        dir.join(r"ryzen_ai_dlls\onnxruntime_vitisai_ep.dll"),
        dir.join(r"ryzen_ai_dlls\onnxruntime_providers_vitisai.dll"),
        dir.join(r"bin\onnxruntime_vitisai_ep.dll"),
        dir.join(r"bin\onnxruntime_providers_vitisai.dll"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

fn discover_ryzen_ai_sdk_vitis_dlls() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(env_root) = std::env::var("RYZEN_AI_INSTALLATION_PATH") {
        let p = PathBuf::from(env_root.trim());
        if p.exists() {
            roots.push(p);
        }
    }
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
    let rai_parent = PathBuf::from(pf).join("RyzenAI");
    if let Ok(entries) = std::fs::read_dir(&rai_parent) {
        let mut vers: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        vers.sort_by(|a, b| {
            let na = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let nb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            parse_pkg_version_tuple(&format!("_{na}_"))
                .cmp(&parse_pkg_version_tuple(&format!("_{nb}_")))
                .then_with(|| na.cmp(nb))
        });
        for v in vers.into_iter().rev() {
            if !roots.contains(&v) {
                roots.push(v);
            }
        }
    }

    let mut out = Vec::new();
    for root in roots {
        for sub in ["deployment", "voe-4.0-win_amd64", "onnxruntime\\bin", ""] {
            let dir = if sub.is_empty() { root.clone() } else { root.join(sub) };
            if let Some(dll) = find_vitis_dll_in_dir(&dir) {
                if !out.contains(&dll) {
                    out.push(dll);
                }
            }
        }
    }
    out
}

#[cfg(windows)]
fn query_appx_vitis_eps(all_users: bool) -> Vec<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let cmd = if all_users {
        "Get-AppxPackage -AllUsers | Where-Object { $_.Name -like '*WinML.AMD.NPU*' -or $_.Name -like '*VitisAI*' } | Sort-Object { [version]$_.Version } -Descending | ForEach-Object { $_.InstallLocation }"
    } else {
        "Get-AppxPackage | Where-Object { $_.Name -like '*WinML.AMD.NPU*' -or $_.Name -like '*VitisAI*' } | Sort-Object { [version]$_.Version } -Descending | ForEach-Object { $_.InstallLocation }"
    };
    let Ok(out) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let loc = line.trim();
        if loc.is_empty() {
            continue;
        }
        if let Some(dll) = find_vitis_dll_in_dir(Path::new(loc)) {
            let s = dll.to_string_lossy().into_owned();
            if !found.iter().any(|x: &String| x.eq_ignore_ascii_case(&s)) {
                found.push(s);
            }
        }
    }
    found
}

#[cfg(not(windows))]
fn query_appx_vitis_eps(_all_users: bool) -> Vec<String> {
    Vec::new()
}

pub fn find_all_vitis_ep_dlls(base_dir: &Path) -> Vec<String> {
    fn push_unique(found: &mut Vec<String>, s: String) {
        if !s.is_empty() && !found.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
            found.push(s);
        }
    }
    let mut found: Vec<String> = Vec::new();

    if let Ok(env_path) = std::env::var("ALLY_FG_VITIS_EP") {
        let p = PathBuf::from(env_path.trim());
        if p.exists() {
            push_unique(&mut found, p.to_string_lossy().into_owned());
        }
    }
    if let Some(local) = find_vitis_dll_in_dir(base_dir) {
        push_unique(&mut found, local.to_string_lossy().into_owned());
    }
    for dll in query_appx_vitis_eps(false) {
        push_unique(&mut found, dll);
    }
    if let Ok(entries) = std::fs::read_dir(r"C:\Program Files\WindowsApps") {
        let mut matches: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(is_vitis_ep_pkg_name)
                    .unwrap_or(false)
            })
            .collect();
        matches.sort_by(|a, b| {
            let sa = a.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let sb = b.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let pa = sa.to_ascii_lowercase().contains("winml.amd.npu");
            let pb = sb.to_ascii_lowercase().contains("winml.amd.npu");
            pa.cmp(&pb)
                .then_with(|| parse_pkg_version_tuple(sa).cmp(&parse_pkg_version_tuple(sb)))
                .then_with(|| sa.cmp(sb))
        });
        for dir in matches.into_iter().rev() {
            if let Some(dll) = find_vitis_dll_in_dir(&dir) {
                push_unique(&mut found, dll.to_string_lossy().into_owned());
            }
        }
    }
    if found.is_empty() {
        for dll in query_appx_vitis_eps(true) {
            push_unique(&mut found, dll);
        }
    }
    for rai_dll in discover_ryzen_ai_sdk_vitis_dlls() {
        push_unique(&mut found, rai_dll.to_string_lossy().into_owned());
    }
    found
}

pub fn find_vitis_ep_dll(base_dir: &Path) -> String {
    find_all_vitis_ep_dlls(base_dir).into_iter().next().unwrap_or_else(|| {
        r"C:\Program Files\WindowsApps\Microsoft.WinML.AMD.NPU.EP.Framework.2_2.1000.81.0_x64__8wekyb3d8bbwe\ExecutionProvider\onnxruntime_vitisai_ep.dll".to_string()
    })
}

/// Set an environment variable in BOTH the Win32 process block (`std::env::set_var` /
/// `SetEnvironmentVariableW`) AND the MSVC Universal CRT `_environ` table (`ucrtbase!_wputenv_s`).
///
/// Rust's `std::env::set_var` only updates Win32 `SetEnvironmentVariableW`, which is invisible
/// to C/C++ `std::getenv()` inside dynamically linked MSVC DLLs (`onnxruntime_vitisai_ep.dll`,
/// `waic_mlir.dll`, `xrt_core.dll`, glog). Calling `_wputenv_s` keeps both worlds synchronized.
pub fn set_process_env_var(key: &str, val: &str) {
    std::env::set_var(key, val);
    #[cfg(windows)]
    unsafe {
        type WPutEnvS = unsafe extern "C" fn(*const u16, *const u16) -> i32;
        let hmod = GetModuleHandleW(w!("ucrtbase.dll"))
            .or_else(|_| LoadLibraryW(w!("ucrtbase.dll")));
        if let Ok(h) = hmod {
            if let Some(p) = GetProcAddress(h, s!("_wputenv_s")) {
                let func: WPutEnvS = std::mem::transmute(p);
                let kw: Vec<u16> = key.encode_utf16().chain(std::iter::once(0)).collect();
                let vw: Vec<u16> = val.encode_utf16().chain(std::iter::once(0)).collect();
                let _ = func(kw.as_ptr(), vw.as_ptr());
            }
        }
    }
}

/// Apply WinML VitisAI EP 2.x residency-controller crash guard (`WindowsAppSDK#7027`), enable
/// glog stderr output so native `LOG(FATAL)` diagnostics are captured, and prepend ONNX Runtime
/// + VitisAI EP directories to `PATH` so transitive dependencies (`onnxruntime_providers_shared.dll`,
/// `vaip_core.dll`, `xrt_core.dll`) resolve cleanly on Ryzen AI Max+ 395 handhelds.
pub fn prepare_npu_dll_environment(base_dir: &Path, ort_dll: &str, vitis_dll: &str) {
    let residency_val = std::env::var("Runtime.disable_residency_controller")
        .unwrap_or_else(|_| "false".to_string());
    set_process_env_var("Runtime.disable_residency_controller", &residency_val);
    if std::env::var_os("GLOG_logtostderr").is_none() {
        set_process_env_var("GLOG_logtostderr", "1");
    }

    let mut add_dirs: Vec<PathBuf> = Vec::new();
    if base_dir.exists() {
        add_dirs.push(base_dir.to_path_buf());
    }
    if let Some(ort_parent) = Path::new(ort_dll).parent() {
        if !ort_parent.as_os_str().is_empty() && ort_parent.exists() && !add_dirs.contains(&ort_parent.to_path_buf()) {
            add_dirs.push(ort_parent.to_path_buf());
        }
    }
    if let Some(v_parent) = Path::new(vitis_dll).parent() {
        if !v_parent.as_os_str().is_empty() && v_parent.exists() {
            let vp = v_parent.to_path_buf();
            if !add_dirs.contains(&vp) {
                add_dirs.push(vp);
            }
            if let Some(grand) = v_parent.parent() {
                let folder = v_parent
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(folder.as_str(), "executionprovider" | "deployment" | "bin" | "ryzen_ai_dlls")
                    && grand.exists()
                {
                    let gp = grand.to_path_buf();
                    if !add_dirs.contains(&gp) {
                        add_dirs.push(gp);
                    }
                }
            }
        }
    }

    if !add_dirs.is_empty() {
        let cur_path = std::env::var("PATH").unwrap_or_default();
        let cur_lower = cur_path.to_ascii_lowercase();
        let mut prefix_parts: Vec<String> = Vec::new();
        for d in add_dirs {
            let s = d.to_string_lossy().into_owned();
            if !cur_lower.contains(&s.to_ascii_lowercase()) {
                prefix_parts.push(s);
            }
        }
        if !prefix_parts.is_empty() {
            let joined = if cur_path.is_empty() {
                prefix_parts.join(";")
            } else {
                format!("{};{cur_path}", prefix_parts.join(";"))
            };
            set_process_env_var("PATH", &joined);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strix_halo_dual_ccd_pins_to_secondary_ccd_while_single_ccd_stays_unpinned() {
        // Ryzen AI Max+ 395: 2× 8-core / 16-thread Zen 5 CCDs (CCD0 = 0x0000_FFFF, CCD1 = 0xFFFF_0000)
        let strix_halo_l3 = [0x0000_FFFFusize, 0xFFFF_0000usize];
        assert_eq!(
            select_npu_ccd_affinity_mask(&strix_halo_l3, 0xFFFF_FFFF),
            Some(0xFFFF_0000)
        );

        // Respects restricted process affinity mask
        assert_eq!(
            select_npu_ccd_affinity_mask(&strix_halo_l3, 0x0FFF_FFFF),
            Some(0x0FFF_0000)
        );

        // Single-CCD handhelds (e.g. Ryzen AI Z2 Extreme / Max+ 388): no forced pinning
        let single_ccd = [0x0000_FFFFusize];
        assert_eq!(select_npu_ccd_affinity_mask(&single_ccd, 0x0000_FFFF), None);
    }

    #[test]
    fn env_affinity_override_parses_hex_decimal_and_off() {
        assert_eq!(parse_env_affinity_override("0xFFFF0000"), Some(Some(0xFFFF_0000)));
        assert_eq!(parse_env_affinity_override("0"), Some(None));
        assert_eq!(parse_env_affinity_override("off"), Some(None));
        assert_eq!(parse_env_affinity_override(""), None);
    }

    #[test]
    fn high_refresh_pacing_scales_to_144_and_165hz_on_strix_halo_handhelds() {
        // External 4K 60 Hz monitor (e.g. ZIMO M1): 31.5 FPS * 2X and 30 FPS * 4X lock cleanly to 60.0 FPS
        assert!((compute_target_output_fps(0, 31.5, 60, None) - 60.0).abs() < 1e-6);
        assert!((compute_target_output_fps(5, 30.0, 60, None) - 60.0).abs() < 1e-6);
        // 165 Hz AYANEO NEXT II OLED: 55 FPS * 3X = 165 FPS; 60 FPS * 3X clamps cleanly at 165 FPS
        assert!((compute_target_output_fps(1, 55.0, 165, None) - 165.0).abs() < 1e-6);
        assert!((compute_target_output_fps(1, 60.0, 165, None) - 165.0).abs() < 1e-6);
        // 120 Hz GPD Win 5 / OneXFly Apex: 55 FPS * 3X clamps at 120 FPS
        assert!((compute_target_output_fps(1, 55.0, 120, None) - 120.0).abs() < 1e-6);
        // Explicit adaptive targets A144 (mode 7) and A165 (mode 8)
        assert!((compute_target_output_fps(7, 48.0, 144, None) - 144.0).abs() < 1e-6);
        assert!((compute_target_output_fps(8, 55.0, 165, None) - 165.0).abs() < 1e-6);
    }

    #[test]
    fn mode_menu_order_covers_all_nine_modes_uniquely() {
        let mut sorted = MODE_MENU_ORDER.to_vec();
        sorted.sort();
        assert_eq!(sorted, vec![0, 1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn pkg_version_tuple_sorts_semantically() {
        let v81 = parse_pkg_version_tuple("Microsoft.WinML.AMD.NPU.EP.Framework.2_2.1000.81.0_x64__8wekyb3d8bbwe");
        let v105 = parse_pkg_version_tuple("Microsoft.WinML.AMD.NPU.EP.Framework.2_2.1000.105.0_x64__8wekyb3d8bbwe");
        assert_eq!(v81, [2, 1000, 81, 0]);
        assert_eq!(v105, [2, 1000, 105, 0]);
        assert!(v105 > v81);
    }
}
