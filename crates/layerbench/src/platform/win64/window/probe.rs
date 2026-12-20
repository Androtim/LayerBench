use super::super::ffi::{
    CW_USEDEFAULT, CreateWindowExW, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DefWindowProcW, DestroyWindow, DpiAwarenessContext,
    GetClientRect, GetLastError, GetModuleHandleW, HINSTANCE, HWND, IsIconic, LPARAM, LRESULT,
    LoadCursorW, MINMAXINFO, MONITOR_DEFAULTTONEAREST, MONITORINFO, RECT, RegisterClassExW,
    SW_MINIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW,
    SetWindowPos, ShowWindow, UnregisterClassW, WINDOWINFO, WM_DESTROY, WM_GETMINMAXINFO, WM_SIZE,
    WM_USER, WNDCLASSEXW, WPARAM, WS_OVERLAPPEDWINDOW, WindowProbeFns, to_wide,
};
use super::pump_messages_briefly;
use crate::json::JsonValue;
use crate::platform::window_probe::{
    DpiMode, DpiScope, Geometry, Placement, Probe, Rect, Show, close_probe,
};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

const STYLE: u32 = WS_OVERLAPPEDWINDOW;
const EX_STYLE: u32 = 0;
static MINIMIZED_SEEN: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            if lparam != 0 {
                let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                info.ptMaxTrackSize.x = 4096;
                info.ptMaxTrackSize.y = 4096;
            }
            0
        }
        WM_SIZE => {
            if lparam & 0xFFFF_FFFF == 0 {
                MINIMIZED_SEEN.store(true, Ordering::SeqCst);
            }
            0
        }
        WM_DESTROY => 0,
        m if m == WM_USER + 1 => (wparam as isize).wrapping_add(lparam),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

impl From<RECT> for Rect {
    fn from(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

fn last_error(api: &str) -> String {
    format!("{api} failed (Win32 error {})", unsafe { GetLastError() })
}

pub(super) struct ProbeWindow {
    hwnd: HWND,
    class_name: Vec<u16>,
    registered: bool,
    hinst: HINSTANCE,
    fns: WindowProbeFns,
    dpi: DpiScope<DpiAwarenessContext>,
}

impl ProbeWindow {
    pub fn new() -> Self {
        let fns = WindowProbeFns::load();
        let dpi = DpiScope::enter(fns.set_context.map(|set| {
            move |mode| {
                let context = match mode {
                    DpiMode::PerMonitorV2 => DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                    DpiMode::PerMonitorV1 => DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
                    DpiMode::Inherited => unreachable!(),
                };
                let previous = unsafe { set(context) };
                if previous.is_null() {
                    Err(last_error(&format!(
                        "SetThreadDpiAwarenessContext ({mode:?})"
                    )))
                } else {
                    Ok(previous)
                }
            }
        }));
        Self {
            hwnd: ptr::null_mut(),
            class_name: to_wide("LayerBenchProbeWndClass"),
            registered: false,
            hinst: ptr::null_mut(),
            fns,
            dpi,
        }
    }
}

impl Probe for ProbeWindow {
    fn create_hidden(&mut self) -> Result<(), String> {
        if self.fns.is_visible.is_none() {
            return Err("IsWindowVisible unavailable".into());
        }
        self.hinst = unsafe { GetModuleHandleW(ptr::null()) };
        if self.hinst.is_null() {
            return Err(last_error("GetModuleHandleW"));
        }
        let title = to_wide("LayerBench Probe");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: self.hinst,
            hIcon: ptr::null_mut(),
            hCursor: unsafe { LoadCursorW(ptr::null_mut(), 32512usize as *const u16) },
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: self.class_name.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        if unsafe { RegisterClassExW(&wc) } == 0 {
            return Err(last_error("RegisterClassExW"));
        }
        self.registered = true;
        self.hwnd = unsafe {
            CreateWindowExW(
                EX_STYLE,
                self.class_name.as_ptr(),
                title.as_ptr(),
                STYLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                ptr::null_mut(),
                ptr::null_mut(),
                self.hinst,
                ptr::null_mut(),
            )
        };
        if self.hwnd.is_null() {
            return Err(last_error("CreateWindowExW"));
        }
        Ok(())
    }

    fn geometry(&self, geometry: &mut Geometry) -> Result<(i32, i32), String> {
        if let Some(get_dpi) = self.fns.get_dpi {
            let dpi = unsafe { get_dpi(self.hwnd) };
            if dpi == 0 {
                return Err("GetDpiForWindow returned zero".into());
            }
            geometry.dpi = Some(dpi);
        }
        let monitor_from_window = self
            .fns
            .monitor_from_window
            .ok_or("MonitorFromWindow unavailable")?;
        let monitor = unsafe { monitor_from_window(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        if monitor.is_null() {
            return Err("MonitorFromWindow returned NULL".into());
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor_info = self.fns.monitor_info.ok_or("GetMonitorInfoW unavailable")?;
        if unsafe { monitor_info(monitor, &mut info) } == 0 {
            return Err("GetMonitorInfoW failed".into());
        }
        geometry.work_area = Some(info.rcWork.into());
        let mut info = WINDOWINFO {
            cbSize: std::mem::size_of::<WINDOWINFO>() as u32,
            ..Default::default()
        };
        let window_info = self.fns.window_info.ok_or("GetWindowInfo unavailable")?;
        if unsafe { window_info(self.hwnd, &mut info) } == 0 {
            return Err(last_error("GetWindowInfo"));
        }
        geometry.frame(
            self.dpi.mode,
            self.fns.adjust_rect.map(|adjust| {
                move |dpi| {
                    let mut rect = RECT {
                        right: 1,
                        bottom: 1,
                        ..RECT::default()
                    };
                    if unsafe { adjust(&mut rect, info.dwStyle, 0, info.dwExStyle, dpi) } == 0 {
                        return Err("AdjustWindowRectExForDpi failed".into());
                    }
                    Rect::from(rect).frame_size(Rect {
                        right: 1,
                        bottom: 1,
                        ..Rect::default()
                    })
                }
            }),
            || {
                // Both rectangles come from one query on the same thread.
                // In PMv1, the actual non-client area can use a different
                // scale from the window's reported monitor DPI.
                Rect::from(info.rcWindow).frame_size(info.rcClient.into())
            },
        )?;
        let outer = self.window_rect()?;
        Ok((outer.left, outer.top))
    }

    fn set_position(&self, placement: Placement) -> Result<(), String> {
        if unsafe {
            SetWindowPos(
                self.hwnd,
                ptr::null_mut(),
                placement.position.0,
                placement.position.1,
                placement.outer.0 as i32,
                placement.outer.1 as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        } == 0
        {
            return Err(last_error("SetWindowPos"));
        }
        pump_messages_briefly();
        Ok(())
    }

    fn show(&self, action: Show) {
        let command = match action {
            Show::Normal => SW_SHOWNOACTIVATE,
            Show::Minimize => {
                MINIMIZED_SEEN.store(false, Ordering::SeqCst);
                SW_MINIMIZE
            }
            Show::Restore => SW_RESTORE,
        };
        // The return value describes the previous visibility.
        unsafe { ShowWindow(self.hwnd, command) };
        pump_messages_briefly();
    }

    fn echo(&self) -> isize {
        let echo = unsafe { SendMessageW(self.hwnd, WM_USER + 1, 0x1000, 0x0234) };
        pump_messages_briefly();
        echo
    }

    fn visible(&self) -> bool {
        self.fns
            .is_visible
            .is_some_and(|is_visible| unsafe { is_visible(self.hwnd) != 0 })
    }

    fn iconic(&self) -> bool {
        unsafe { IsIconic(self.hwnd) != 0 }
    }

    fn minimized_message(&self) -> bool {
        MINIMIZED_SEEN.load(Ordering::SeqCst)
    }

    fn client_size(&self) -> Result<(u32, u32), String> {
        let mut rect = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut rect) } == 0 {
            return Err(last_error("GetClientRect"));
        }
        Rect::from(rect).size()
    }

    fn window_rect(&self) -> Result<Rect, String> {
        let mut rect = RECT::default();
        let window_rect = self.fns.window_rect.ok_or("GetWindowRect unavailable")?;
        if unsafe { window_rect(self.hwnd, &mut rect) } == 0 {
            return Err(last_error("GetWindowRect"));
        }
        let rect = Rect::from(rect);
        let (w, h) = rect.size()?;
        if w == 0 || h == 0 {
            return Err(format!("Empty window rectangle: {rect:?}"));
        }
        Ok(rect)
    }

    fn close(&mut self) -> Vec<String> {
        close_probe(
            || {
                if !self.hwnd.is_null() {
                    if unsafe { DestroyWindow(self.hwnd) } == 0 {
                        return Err(last_error("DestroyWindow"));
                    }
                    self.hwnd = ptr::null_mut();
                    pump_messages_briefly();
                }
                Ok(())
            },
            || {
                if self.registered {
                    if unsafe { UnregisterClassW(self.class_name.as_ptr(), self.hinst) } == 0 {
                        return Err(last_error("UnregisterClassW"));
                    }
                    self.registered = false;
                }
                Ok(())
            },
            || {
                self.dpi.restore(|old| {
                    let set = self
                        .fns
                        .set_context
                        .expect("a previous context requires the setter");
                    if unsafe { set(old) }.is_null() {
                        Err(last_error("SetThreadDpiAwarenessContext (restore)"))
                    } else {
                        Ok(())
                    }
                })
            },
        )
    }

    fn dpi_report(&self, report: &mut JsonValue) {
        self.dpi.add_to_report(report);
    }
}

impl Drop for ProbeWindow {
    fn drop(&mut self) {
        // Also try cleanup on unwinding, and retry any unsuccessful releases.
        let _ = self.close();
    }
}
