//! Per-Window Windows Graphics Capture (WGC) + Live 3D Presenter Coordination.
//!
//! Why per-window WGC (`IGraphicsCaptureItemInterop::CreateForWindow`):
//!   Upstream Ally FrameGen uses full-monitor `IDXGIOutput1::DuplicateOutput` and marks its
//!   fullscreen topmost overlay `WDA_EXCLUDEFROMCAPTURE` to avoid capturing itself. However,
//!   `WDA_EXCLUDEFROMCAPTURE` makes all generated frames invisible to downstream spatial 3D
//!   engines such as Live 3D NPU (`wgc_monitor`, `dxgi`, `wgc_window`).
//!
//!   By capturing the target game `HWND` directly from DWM via zero-copy D3D11 WGC, Ally FrameGen
//!   never captures its own overlay or Live 3D's presenter window. That allows Ally FrameGen's
//!   120–165 Hz overlay window to use `WDA_NONE` (100% capturable by Live 3D NPU without mirror
//!   feedback loops), while automatically slotting below `Live3DAuraNPU_*` in single-screen 3D
//!   mode and suppressing 2D HUD badges during active 3D stereo synthesis.

use std::ffi::c_void;
use std::path::Path;
use windows::core::{IInspectable, Interface, HSTRING, PWSTR};
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, SetEvent, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoGetActivationFactory, RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug)]
pub struct TargetWindowInfo {
    pub hwnd: HWND,
    pub exe_lower: String,
    pub bounds: WindowBounds,
}

/// System shells, Strix Halo handheld companion overlays (GPD / OneXPlayer / AYANEO / ASUS),
/// desktop browsers/chat/dev tools, game launchers, frame-rate profilers, and Live 3D executables
/// that must never steal game profile or WGC focus when alt-tabbing.
pub fn is_ignored_capture_exe(exe_lower: &str) -> bool {
    const IGNORED: &[&str] = &[
        // Self & Windows shell / system processes
        "ally_fg.exe",
        "npu_fg.exe",
        "explorer.exe",
        "searchhost.exe",
        "shellexperiencehost.exe",
        "startmenuexperiencehost.exe",
        "applicationframehost.exe",
        "textinputhost.exe",
        "taskmgr.exe",
        "lockapp.exe",
        "dwm.exe",
        "gamingservicesui.exe",
        "pickerhost.exe",
        "gamebar.exe",
        "gamebarftserver.exe",
        "xboxpcappft.exe",
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "conhost.exe",
        "windowsterminal.exe",
        "openconsole.exe",
        "snippingtool.exe",
        "screenclippinghost.exe",
        "notepad.exe",
        "mspaint.exe",
        "systemsettings.exe",
        // Desktop browsers, chat, dev, and streaming apps
        "chrome.exe",
        "msedge.exe",
        "firefox.exe",
        "brave.exe",
        "opera.exe",
        "vivaldi.exe",
        "arc.exe",
        "discord.exe",
        "slack.exe",
        "telegram.exe",
        "line.exe",
        "wechat.exe",
        "antigravity.exe",
        "code.exe",
        "cursor.exe",
        "devenv.exe",
        "obs64.exe",
        "obs32.exe",
        "sharex.exe",
        "spotify.exe",
        // Game launchers & third-party framegen utilities
        "losslessscaling.exe",
        "steamwebhelper.exe",
        "epicgameslauncher.exe",
        "battle.net.exe",
        "riotclientservices.exe",
        "eadesktop.exe",
        "upc.exe",
        "galaxyclient.exe",
        "ffxivlauncher.exe",
        "ffxivlaunchertc.exe",
        "ffxiv_boot.exe",
        "ffxiv_sysinfo.exe",
        // ASUS ROG Ally / Flow Z13
        "armourycrate.exe",
        "armourycrate.usersessionhelper.exe",
        "armourycratese.usersessionhelper.exe",
        "acse.exe",
        // GPD Win 5 (Ryzen AI Max+ 395)
        "motionassistant.exe",
        "gpdassistant.exe",
        "wincontrols.exe",
        // OneXPlayer OneXFly Apex / Super X (Ryzen AI Max+ 395)
        "onexconsole.exe",
        "oxpconsole.exe",
        "onexplayer.exe",
        // AYANEO NEXT II (Ryzen AI Max+ 395)
        "ayaspace.exe",
        "ayaspace2.exe",
        "ayaneo.exe",
        // Universal handheld & OSD utilities
        "handheldcompanion.exe",
        "rtss.exe",
        "rivatunerstatisticsserver.exe",
        "msiafterburner.exe",
        "presentmon.exe",
        "capframex.exe",
        // Live 3D spatializers / stereo presenters
        "live3d-npu.exe",
        "live3d.exe",
        "foldholo.exe",
    ];
    IGNORED.contains(&exe_lower)
}

/// Returns true if a window class or title belongs to Live 3D NPU (presenter or control GUI).
pub fn is_live3d_window(class_name: &str, title: &str) -> bool {
    if class_name.starts_with("Live3DAuraNPU_") {
        return true;
    }
    let tl = title.trim().to_ascii_lowercase();
    tl == "live 3d aura (pure npu)"
        || tl.starts_with("live 3d npu")
        || tl.contains("live 3d aura")
}

/// Returns true specifically for the active fullscreen/borderless Live 3D stereo presenter window.
pub fn is_live3d_presenter_window(class_name: &str, title: &str) -> bool {
    if class_name.starts_with("Live3DAuraNPU_") {
        return true;
    }
    title.trim().eq_ignore_ascii_case("Live 3D Aura (Pure NPU)")
}

pub fn is_desktop_or_shell_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Ally_FG_DX11_CLS"
            | "XamlExplorerHostIslandWindow"
            | "TopLevelWindowForOverflowXamlIsland"
    )
}

fn read_window_class(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let n = GetClassNameW(hwnd, &mut buf);
        if n <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }
}

fn read_window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        if n <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }
}

pub fn query_window_exe_lower(hwnd: HWND) -> Option<(u32, String)> {
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let exe = Path::new(&full).file_name()?.to_string_lossy().to_ascii_lowercase();
        Some((pid, exe))
    }
}

/// Query DWM visible window frame bounds (excludes invisible Windows 11 drop-shadow borders
/// so overlay dimensions match `Windows.Graphics.Capture` `CreateForWindow` 1:1).
pub fn get_window_capture_bounds(hwnd: HWND) -> Option<WindowBounds> {
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        let mut rect = RECT::default();
        let dwm_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok();
        if !dwm_ok && GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w < 128 || h < 96 {
            return None;
        }
        Some(WindowBounds {
            x: rect.left,
            y: rect.top,
            w: w as u32,
            h: h as u32,
        })
    }
}

/// Inspect the current foreground window and return it if it is a valid capturable game/app window.
pub fn inspect_capturable_foreground_window(own_pid: u32, own_hwnd: HWND) -> Option<TargetWindowInfo> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == own_hwnd {
            return None;
        }
        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return None;
        }
        let cls = read_window_class(fg);
        if is_desktop_or_shell_class(&cls) {
            return None;
        }
        let title = read_window_title(fg);
        if is_live3d_window(&cls, &title) {
            return None;
        }
        let bounds = get_window_capture_bounds(fg)?;
        if bounds.w < 200 || bounds.h < 150 {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == own_pid {
            return None;
        }
        let exe_lower = match query_window_exe_lower(fg) {
            Some((_, exe)) => {
                if is_ignored_capture_exe(&exe) {
                    return None;
                }
                exe
            }
            None => {
                // Elevated or kernel anti-cheat (EAC/BattlEye/Vanguard) game window where
                // OpenProcess is denied — still capturable via DWM WGC CreateForWindow!
                let tag: String = title
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .take(24)
                    .collect::<String>()
                    .to_ascii_lowercase();
                if tag.is_empty() {
                    format!("protected_hwnd_{pid}.exe")
                } else {
                    format!("protected_{tag}.exe")
                }
            }
        };
        Some(TargetWindowInfo {
            hwnd: fg,
            exe_lower,
            bounds,
        })
    }
}

/// Verify that a previously locked game window is still open, visible, and unminimized.
pub fn is_target_window_still_alive(hwnd: HWND) -> Option<WindowBounds> {
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        if !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
    }
    get_window_capture_bounds(hwnd)
}

/// Detect an active Live 3D NPU stereo presenter window (`Live3DAuraNPU_*`), if running.
/// Used to:
///   1. Keep Ally FrameGen's overlay immediately below Live 3D's presenter in single-screen 3D mode,
///   2. Auto-suppress Ally FrameGen's 2D FPS/graph HUD so Depth Anything V2 + MPI Stereo get clean frames,
///   3. Use cooperative NPU watchdog tolerances while sharing the XDNA 2 NPU.
pub fn find_active_live3d_presenter_hwnd() -> Option<HWND> {
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let cls = read_window_class(hwnd);
        let title = if cls.starts_with("Live3DAuraNPU_") {
            String::new()
        } else {
            read_window_title(hwnd)
        };
        if is_live3d_presenter_window(&cls, &title) {
            let out_ptr = lparam.0 as *mut Option<HWND>;
            *out_ptr = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut found: Option<HWND> = None;
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut found as *mut Option<HWND> as isize));
    }
    found
}

pub struct WgcAcquiredFrame {
    pub texture: ID3D11Texture2D,
    pub content_w: u32,
    pub content_h: u32,
    pub qpc_100ns: i64,
}

pub struct WgcWindowCapture {
    pub target_hwnd: HWND,
    winrt_dev: IDirect3DDevice,
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    pool_size: SizeInt32,
    arrived_token: Option<EventRegistrationToken>,
}

impl WgcWindowCapture {
    pub fn new(
        d3d_device: &ID3D11Device,
        target_hwnd: HWND,
        wake_event_raw: isize,
    ) -> Result<Self, String> {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);

            let dxgi_dev: IDXGIDevice = d3d_device
                .cast()
                .map_err(|e| format!("ID3D11Device->IDXGIDevice cast failed: {e}"))?;
            let inspectable = CreateDirect3D11DeviceFromDXGIDevice(&dxgi_dev)
                .map_err(|e| format!("CreateDirect3D11DeviceFromDXGIDevice failed: {e}"))?;
            let winrt_dev: IDirect3DDevice = inspectable
                .cast()
                .map_err(|e| format!("IInspectable->IDirect3DDevice cast failed: {e}"))?;

            let class_id = HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureItem");
            let interop: IGraphicsCaptureItemInterop = RoGetActivationFactory(&class_id)
                .map_err(|e| format!("RoGetActivationFactory(GraphicsCaptureItem) failed: {e}"))?;
            let item: GraphicsCaptureItem = interop
                .CreateForWindow(target_hwnd)
                .map_err(|e| format!("CreateForWindow({:?}) failed: {e}", target_hwnd.0))?;

            let size = item
                .Size()
                .map_err(|e| format!("GraphicsCaptureItem::Size failed: {e}"))?;
            if size.Width < 64 || size.Height < 64 {
                return Err(format!("Target window size too small for WGC ({}x{})", size.Width, size.Height));
            }

            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &winrt_dev,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                3,
                size,
            )
            .map_err(|e| format!("Direct3D11CaptureFramePool::CreateFreeThreaded failed: {e}"))?;

            let arrived_token = if wake_event_raw != 0 {
                let handler =
                    TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(
                        move |_sender, _args| {
                            let _ = SetEvent(HANDLE(wake_event_raw as *mut c_void));
                            Ok(())
                        },
                    );
                pool.FrameArrived(&handler).ok()
            } else {
                None
            };

            let session = pool
                .CreateCaptureSession(&item)
                .map_err(|e| format!("CreateCaptureSession failed: {e}"))?;

            // Disable OS cursor & yellow border in captured game texture (clean input for NPU + Live 3D!)
            let _ = session.SetIsCursorCaptureEnabled(false);
            let _ = session.SetIsBorderRequired(false);

            session
                .StartCapture()
                .map_err(|e| format!("GraphicsCaptureSession::StartCapture failed: {e}"))?;

            Ok(Self {
                target_hwnd,
                winrt_dev,
                _item: item,
                pool,
                session,
                pool_size: size,
                arrived_token,
            })
        }
    }

    /// Drain the WGC frame pool and return the freshest arrived D3D11 frame (if any).
    pub fn try_acquire_latest(&mut self) -> Result<Option<WgcAcquiredFrame>, String> {
        let mut latest: Option<Direct3D11CaptureFrame> = None;
        loop {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => {
                    if let Some(prev) = latest.replace(frame) {
                        let _ = prev.Close();
                    }
                }
                Err(e) if e.code().0 == 0 => {
                    // S_OK with nullptr -> no more frames currently queued in pool
                    break;
                }
                Err(e) => {
                    if let Some(prev) = latest.take() {
                        let _ = prev.Close();
                    }
                    return Err(format!("TryGetNextFrame error: {e}"));
                }
            }
        }

        let Some(frame) = latest else {
            return Ok(None);
        };

        let res = (|| -> Result<Option<WgcAcquiredFrame>, String> {
            let content_size = frame
                .ContentSize()
                .map_err(|e| format!("Frame::ContentSize failed: {e}"))?;
            let qpc_100ns = frame
                .SystemRelativeTime()
                .map(|ts| ts.Duration)
                .unwrap_or(0);

            if content_size.Width < 64 || content_size.Height < 64 {
                return Ok(None);
            }

            let surface = frame
                .Surface()
                .map_err(|e| format!("Frame::Surface failed: {e}"))?;
            let access: IDirect3DDxgiInterfaceAccess = surface
                .cast()
                .map_err(|e| format!("IDirect3DSurface->IDirect3DDxgiInterfaceAccess failed: {e}"))?;
            let texture: ID3D11Texture2D = unsafe {
                access
                    .GetInterface()
                    .map_err(|e| format!("IDirect3DDxgiInterfaceAccess::GetInterface failed: {e}"))?
            };

            if content_size.Width != self.pool_size.Width || content_size.Height != self.pool_size.Height {
                self.pool_size = content_size;
                let _ = self.pool.Recreate(
                    &self.winrt_dev,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    3,
                    content_size,
                );
            }

            Ok(Some(WgcAcquiredFrame {
                texture,
                content_w: content_size.Width as u32,
                content_h: content_size.Height as u32,
                qpc_100ns,
            }))
        })();

        let _ = frame.Close();
        res
    }
}

impl Drop for WgcWindowCapture {
    fn drop(&mut self) {
        if let Some(tok) = self.arrived_token.take() {
            let _ = self.pool.RemoveFrameArrived(tok);
        }
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_capture_exes_include_strix_halo_handheld_overlays_and_live3d() {
        for ignored in [
            "ally_fg.exe",
            "armourycrate.exe",
            "motionassistant.exe",
            "onexconsole.exe",
            "ayaspace2.exe",
            "handheldcompanion.exe",
            "live3d-npu.exe",
            "foldholo.exe",
            "antigravity.exe",
            "discord.exe",
            "snippingtool.exe",
            "chrome.exe",
            "ffxivlaunchertc.exe",
            "losslessscaling.exe",
        ] {
            assert!(is_ignored_capture_exe(ignored), "{ignored} should be ignored");
        }
        assert!(!is_ignored_capture_exe("ffxiv_dx11.exe"));
        assert!(!is_ignored_capture_exe("cyberpunk2077.exe"));
        assert!(!is_ignored_capture_exe("forzahorizon5.exe"));
        assert!(!is_ignored_capture_exe("ds.exe"));
    }

    #[test]
    fn live3d_window_detection_distinguishes_presenter_and_gui_from_games() {
        assert!(is_live3d_presenter_window("Live3DAuraNPU_14070312", "Live 3D Aura (Pure NPU)"));
        assert!(is_live3d_presenter_window("CustomCls", "Live 3D Aura (Pure NPU)"));
        assert!(is_live3d_window("TkTopLevel", "Live 3D NPU — AMD XDNA 2 即時 2D 轉 3D"));
        assert!(!is_live3d_presenter_window("TkTopLevel", "Live 3D NPU — AMD XDNA 2 即時 2D 轉 3D"));
        assert!(!is_live3d_window("UnrealWindow", "Black Myth: Wukong"));
    }
}
