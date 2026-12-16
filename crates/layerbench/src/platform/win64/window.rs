//! Suite 08 & Interactive Mode:
//! Win32 CreateWindowExW resize lifecycle, XInput 4-slot probe, Winsock2 loopback TCP probe,
//! closed-loop 60 FPS frame pacer, and live `--interactive` 3D window.

use super::d3d12_scene::D3d12SceneRenderer;
use super::ffi::{
    AF_INET, AdjustWindowRectEx, BITMAPINFO, BITMAPINFOHEADER, BeginPaint,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CW_USEDEFAULT, CloseHandle, CreateWaitableTimerExW,
    CreateWindowExW, DIB_RGB_COLORS, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ERROR_DEVICE_NOT_CONNECTED, EndPaint, GetAsyncKeyState, GetClientRect, GetDC, GetModuleHandleW,
    HWND, INVALID_SOCKET, IPPROTO_TCP, LPARAM, LRESULT, LoadCursorW, MSG, PAINTSTRUCT, PM_REMOVE,
    PeekMessageW, PostQuitMessage, QpcClock, RECT, RegisterClassExW, ReleaseDC, SOCK_STREAM,
    SOCKADDR_IN, SOCKET, SOCKET_ERROR, SRCCOPY, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOZORDER, SetWaitableTimer, SetWindowPos, SetWindowTextW, ShowWindow, Sleep,
    StretchDIBits, TIMER_ALL_ACCESS, TranslateMessage, UnregisterClassW, VK_A, VK_D, VK_DOWN, VK_E,
    VK_ESCAPE, VK_LEFT, VK_Q, VK_R, VK_RIGHT, VK_S, VK_SPACE, VK_UP, VK_W, WM_CLOSE, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT, WM_SIZE, WNDCLASSEXW, WPARAM, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE, WSACleanup, WSADATA, WSAStartup, WaitForSingleObject, XINPUT_STATE, accept, bind,
    closesocket, connect, getsockname, listen, load_xinput_get_state, recv, send, socket, to_wide,
};
use super::{sync, veh};
use crate::audio::run_spatial_audio_engine;
use crate::json::JsonValue;
use crate::pak::{decode_mesh_bundle, decode_texture, ensure_and_verify_pak};
use crate::platform::SuiteResult;
use crate::scene::{CameraParams, SceneTextures, render_reference_scene};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static PROBE_LAST_W: AtomicU32 = AtomicU32::new(0);
static PROBE_LAST_H: AtomicU32 = AtomicU32::new(0);
static PROBE_DESTROYED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn probe_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SIZE => {
            let w = (lparam & 0xFFFF) as u32;
            let h = ((lparam >> 16) & 0xFFFF) as u32;
            PROBE_LAST_W.store(w, Ordering::SeqCst);
            PROBE_LAST_H.store(h, Ordering::SeqCst);
            0
        }
        WM_DESTROY => {
            PROBE_DESTROYED.store(true, Ordering::SeqCst);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run_suite() -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let mut errors = Vec::new();

    // 1. Live Win32 CreateWindowExW + Resize lifecycle (1280x720 -> 960x540 -> 1280x720)
    let mut resize_ok = false;
    match test_win32_window_lifecycle() {
        Ok(ok) => {
            resize_ok = ok;
            if !ok {
                errors.push("Win32 window resize verification mismatch".to_string());
            }
        }
        Err(e) => errors.push(e),
    }

    // 2. XInputGetState 4-slot probe
    let (xinput_dll, xinput_connected) = probe_xinput_slots(&mut errors);

    // 3. Winsock2 loopback TCP check
    let ws2_ok = match test_winsock2_loopback() {
        Ok(ok) => {
            if !ok {
                errors.push("Winsock2 loopback payload mismatch".to_string());
            }
            ok
        }
        Err(e) => {
            errors.push(e);
            false
        }
    };

    // 4. Closed-loop 60 FPS frame pacer (90 frames = ~1.5 s)
    let pacer = run_closed_loop_pacer(&clock, 90);
    if pacer.avg_fps < 30.0 || pacer.max_frame_ms > 250.0 {
        errors.push(format!(
            "Frame pacer out of bounds: avg={:.2} FPS, max={:.2} ms",
            pacer.avg_fps, pacer.max_frame_ms
        ));
    }

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = errors.is_empty();

    let mut details = JsonValue::object();
    details.push_field("window_resize_ok", JsonValue::from(resize_ok));
    details.push_field("xinput_dll", JsonValue::from(xinput_dll));
    details.push_field("xinput_connected_slots", JsonValue::from(xinput_connected));
    details.push_field("winsock2_loopback_ok", JsonValue::from(ws2_ok));
    details.push_field("pacer_frames", JsonValue::from(pacer.frames));
    details.push_field("avg_fps", JsonValue::from(pacer.avg_fps));
    details.push_field(
        "one_percent_low_fps",
        JsonValue::from(pacer.one_pct_low_fps),
    );
    details.push_field(
        "point_one_percent_low_fps",
        JsonValue::from(pacer.point_one_pct_low_fps),
    );
    details.push_field("jitter_pct", JsonValue::from(pacer.jitter_pct));
    if !errors.is_empty() {
        details.push_field("errors", JsonValue::from(errors.join("; ")));
    }

    let summary = if passed {
        format!(
            "Resize OK, XInput={}, WS2 OK, {:.1} FPS (1%={:.1}, jitter={:.2}%)",
            xinput_connected, pacer.avg_fps, pacer.one_pct_low_fps, pacer.jitter_pct
        )
    } else {
        errors.join("; ")
    };

    SuiteResult {
        id: "08_input_window_pacing",
        name: "Window, XInput, Winsock2 & 60 FPS Pacer",
        passed,
        duration_ms: elapsed_ms,
        summary,
        details,
    }
}

fn adjust_window_outer_size(client_w: i32, client_h: i32) -> (i32, i32) {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    unsafe {
        AdjustWindowRectEx(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

fn pump_messages_briefly() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn get_client_size(hwnd: HWND) -> (u32, u32) {
    let mut rc = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rc);
    }
    ((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32)
}

fn test_win32_window_lifecycle() -> Result<bool, String> {
    PROBE_LAST_W.store(0, Ordering::SeqCst);
    PROBE_LAST_H.store(0, Ordering::SeqCst);
    PROBE_DESTROYED.store(false, Ordering::SeqCst);

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let class_name = to_wide("LayerBenchProbeWndClass");
    let title = to_wide("LayerBench Probe");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(probe_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: ptr::null_mut(),
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), 32512usize as *const u16) },
        hbrBackground: ptr::null_mut(),
        lpszMenuName: ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: ptr::null_mut(),
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        return Err("RegisterClassExW failed".to_string());
    }

    let (ow1, oh1) = adjust_window_outer_size(1280, 720);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            ow1,
            oh1,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        )
    };
    if hwnd.is_null() {
        unsafe { UnregisterClassW(class_name.as_ptr(), hinst) };
        return Err("CreateWindowExW failed".to_string());
    }

    unsafe {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    pump_messages_briefly();
    let s1 = get_client_size(hwnd);

    let (ow2, oh2) = adjust_window_outer_size(960, 540);
    unsafe {
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            0,
            0,
            ow2,
            oh2,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    pump_messages_briefly();
    let s2 = get_client_size(hwnd);

    let (ow3, oh3) = adjust_window_outer_size(1280, 720);
    unsafe {
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            0,
            0,
            ow3,
            oh3,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    pump_messages_briefly();
    let s3 = get_client_size(hwnd);

    unsafe {
        DestroyWindow(hwnd);
    }
    pump_messages_briefly();
    unsafe {
        UnregisterClassW(class_name.as_ptr(), hinst);
    }

    let ok = s1 == (1280, 720)
        && s2 == (960, 540)
        && s3 == (1280, 720)
        && PROBE_LAST_W.load(Ordering::SeqCst) == 1280
        && PROBE_LAST_H.load(Ordering::SeqCst) == 720
        && PROBE_DESTROYED.load(Ordering::SeqCst);
    Ok(ok)
}

fn probe_xinput_slots(errors: &mut Vec<String>) -> (&'static str, u32) {
    let Some((dll, get_state)) = load_xinput_get_state() else {
        return ("unavailable", 0);
    };
    let mut connected = 0u32;
    for slot in 0..4u32 {
        let mut st = XINPUT_STATE::default();
        let res = unsafe { get_state(slot, &mut st) };
        if res == 0 {
            connected += 1;
        } else if res != ERROR_DEVICE_NOT_CONNECTED {
            errors.push(format!(
                "XInputGetState(slot {slot}) unexpected error {res}"
            ));
        }
    }
    (dll, connected)
}

struct SocketGuard(SOCKET);
impl Drop for SocketGuard {
    fn drop(&mut self) {
        if self.0 != INVALID_SOCKET {
            unsafe {
                closesocket(self.0);
            }
        }
    }
}

fn test_winsock2_loopback() -> Result<bool, String> {
    let mut wsa = WSADATA::default();
    if unsafe { WSAStartup(0x0202, &mut wsa) } != 0 {
        return Err("WSAStartup failed".to_string());
    }
    struct WsaGuard;
    impl Drop for WsaGuard {
        fn drop(&mut self) {
            unsafe {
                WSACleanup();
            }
        }
    }
    let _wsa_guard = WsaGuard;

    let listener = SocketGuard(unsafe { socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) });
    if listener.0 == INVALID_SOCKET {
        return Err("Winsock2 listener socket failed".to_string());
    }

    let loopback_ip = u32::from_be_bytes([127, 0, 0, 1]).to_be();
    let bind_addr = SOCKADDR_IN {
        sin_family: AF_INET as u16,
        sin_port: 0,
        sin_addr: loopback_ip,
        sin_zero: [0; 8],
    };
    let addr_len = std::mem::size_of::<SOCKADDR_IN>() as i32;
    if unsafe { bind(listener.0, &bind_addr, addr_len) } == SOCKET_ERROR {
        return Err("Winsock2 bind failed".to_string());
    }
    if unsafe { listen(listener.0, 1) } == SOCKET_ERROR {
        return Err("Winsock2 listen failed".to_string());
    }

    let mut bound_addr = SOCKADDR_IN::default();
    let mut bound_len = addr_len;
    if unsafe { getsockname(listener.0, &mut bound_addr, &mut bound_len) } == SOCKET_ERROR {
        return Err("Winsock2 getsockname failed".to_string());
    }

    let client = SocketGuard(unsafe { socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) });
    if client.0 == INVALID_SOCKET {
        return Err("Winsock2 client socket failed".to_string());
    }
    if unsafe { connect(client.0, &bound_addr, addr_len) } == SOCKET_ERROR {
        return Err("Winsock2 loopback connect failed".to_string());
    }

    let mut peer_addr = SOCKADDR_IN::default();
    let mut peer_len = addr_len;
    let accepted = SocketGuard(unsafe { accept(listener.0, &mut peer_addr, &mut peer_len) });
    if accepted.0 == INVALID_SOCKET {
        return Err("Winsock2 accept failed".to_string());
    }

    let payload = b"LAYERBENCH_WS2_LOOPBACK_CONFORMANCE_PAYLOAD_64_BYTES_VERIFIED_OK";
    let sent = unsafe { send(client.0, payload.as_ptr(), payload.len() as i32, 0) };
    if sent != payload.len() as i32 {
        return Err("Winsock2 send failed".to_string());
    }
    let mut recv_buf = [0u8; 64];
    let mut got = 0usize;
    while got < payload.len() {
        let n = unsafe {
            recv(
                accepted.0,
                recv_buf[got..].as_mut_ptr(),
                (payload.len() - got) as i32,
                0,
            )
        };
        if n <= 0 {
            return Err("Winsock2 recv failed".to_string());
        }
        got += n as usize;
    }

    Ok(&recv_buf == payload)
}

struct PacerMetrics {
    frames: usize,
    avg_fps: f64,
    one_pct_low_fps: f64,
    point_one_pct_low_fps: f64,
    jitter_pct: f64,
    max_frame_ms: f64,
}

fn run_closed_loop_pacer(clock: &QpcClock, frames: usize) -> PacerMetrics {
    let timer = unsafe {
        let mut h = CreateWaitableTimerExW(
            ptr::null_mut(),
            ptr::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        );
        if h.is_null() {
            h = CreateWaitableTimerExW(ptr::null_mut(), ptr::null(), 0, TIMER_ALL_ACCESS);
        }
        h
    };

    let freq = clock.freq() as f64;
    let target_ticks = freq / 60.0;
    let mut frame_ms = Vec::with_capacity(frames);

    let mut prev_t = clock.now_ticks();
    let mut next_deadline = prev_t as f64 + target_ticks;

    for _ in 0..frames {
        loop {
            let now = clock.now_ticks();
            let rem_ms = ((next_deadline - now as f64) * 1000.0) / freq;
            if rem_ms <= 0.0 {
                break;
            }
            if rem_ms > 1.8 {
                if !timer.is_null() {
                    let wait_ms = (rem_ms - 1.0).max(0.5);
                    let due_100ns = -(wait_ms * 10_000.0) as i64;
                    unsafe {
                        SetWaitableTimer(timer, &due_100ns, 0, ptr::null(), ptr::null_mut(), 0);
                        WaitForSingleObject(timer, 20);
                    }
                } else {
                    unsafe { Sleep(1) };
                }
            } else {
                std::hint::spin_loop();
            }
        }
        let end_t = clock.now_ticks();
        let dt_ms = clock.elapsed_ms(prev_t, end_t).max(0.1);
        frame_ms.push(dt_ms);
        prev_t = end_t;

        next_deadline += target_ticks;
        // Clamp runaway drift if the host pauses momentarily
        if (end_t as f64) - next_deadline > target_ticks * 2.0 {
            next_deadline = end_t as f64 + target_ticks;
        }
    }

    if !timer.is_null() {
        unsafe { CloseHandle(timer) };
    }

    let sum_ms: f64 = frame_ms.iter().sum();
    let mean_ms = sum_ms / frame_ms.len() as f64;
    let avg_fps = 1000.0 / mean_ms;

    let mut sorted = frame_ms.clone();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let n_1pct = (sorted.len() / 100).max(1);
    let n_01pct = (sorted.len() / 1000).max(1);
    let avg_1pct_ms = sorted[..n_1pct].iter().sum::<f64>() / n_1pct as f64;
    let avg_01pct_ms = sorted[..n_01pct].iter().sum::<f64>() / n_01pct as f64;

    let variance =
        frame_ms.iter().map(|&x| (x - mean_ms).powi(2)).sum::<f64>() / frame_ms.len() as f64;
    let jitter_pct = (variance.sqrt() / mean_ms) * 100.0;

    PacerMetrics {
        frames,
        avg_fps,
        one_pct_low_fps: 1000.0 / avg_1pct_ms,
        point_one_pct_low_fps: 1000.0 / avg_01pct_ms,
        jitter_pct,
        max_frame_ms: sorted[0],
    }
}

// ============================================================================
// Interactive Live 3D Window (`LayerBench.exe --interactive`)
// ============================================================================

static INTERACTIVE_RUNNING: AtomicBool = AtomicBool::new(true);
static INTERACTIVE_PAUSED: AtomicBool = AtomicBool::new(false);
static INTERACTIVE_BURST_REQ: AtomicBool = AtomicBool::new(false);
static INTERACTIVE_W: AtomicU32 = AtomicU32::new(1280);
static INTERACTIVE_H: AtomicU32 = AtomicU32::new(720);

unsafe extern "system" fn interactive_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SIZE => {
            let w = (lparam & 0xFFFF) as u32;
            let h = ((lparam >> 16) & 0xFFFF) as u32;
            if w > 0 && h > 0 {
                INTERACTIVE_W.store(w, Ordering::SeqCst);
                INTERACTIVE_H.store(h, Ordering::SeqCst);
            }
            0
        }
        WM_KEYDOWN => {
            let repeated = (lparam & (1 << 30)) != 0;
            if !repeated {
                if wparam == VK_SPACE {
                    let prev = INTERACTIVE_PAUSED.load(Ordering::SeqCst);
                    INTERACTIVE_PAUSED.store(!prev, Ordering::SeqCst);
                } else if wparam == VK_R {
                    INTERACTIVE_BURST_REQ.store(true, Ordering::SeqCst);
                } else if wparam == VK_ESCAPE {
                    INTERACTIVE_RUNNING.store(false, Ordering::SeqCst);
                }
            }
            0
        }
        WM_CLOSE | WM_DESTROY => {
            INTERACTIVE_RUNNING.store(false, Ordering::SeqCst);
            unsafe { PostQuitMessage(0) };
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut ps);
                EndPaint(hwnd, &ps);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run_interactive(pak_path: &Path) -> Result<(), String> {
    let pak = ensure_and_verify_pak(pak_path)?;
    INTERACTIVE_RUNNING.store(true, Ordering::SeqCst);
    INTERACTIVE_PAUSED.store(false, Ordering::SeqCst);
    INTERACTIVE_BURST_REQ.store(false, Ordering::SeqCst);
    INTERACTIVE_W.store(1280, Ordering::SeqCst);
    INTERACTIVE_H.store(720, Ordering::SeqCst);

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let class_name = to_wide("LayerBenchInteractiveWndClass");
    let init_title = to_wide("LayerBench Interactive 3D | Initializing...");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: super::ffi::CS_OWNDC,
        lpfnWndProc: Some(interactive_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: ptr::null_mut(),
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), 32512usize as *const u16) },
        hbrBackground: ptr::null_mut(),
        lpszMenuName: ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: ptr::null_mut(),
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        return Err("RegisterClassExW failed".to_string());
    }

    let (ow, oh) = adjust_window_outer_size(1280, 720);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            init_title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            ow,
            oh,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        )
    };
    if hwnd.is_null() {
        unsafe { UnregisterClassW(class_name.as_ptr(), hinst) };
        return Err("CreateWindowExW failed".to_string());
    }
    unsafe { ShowWindow(hwnd, SW_SHOW) };

    let mut d3d_renderer = D3d12SceneRenderer::new_for_hwnd(&pak, hwnd, 1280, 720).ok();
    let fallback_assets = if d3d_renderer.is_none() {
        Some((
            decode_mesh_bundle(pak.get_entry_bytes("meshes/architectural_scene.bin")?)?,
            decode_texture(pak.get_entry_bytes("textures/courtyard_albedo.tex")?)?,
            decode_texture(pak.get_entry_bytes("textures/courtyard_normal.tex")?)?,
            decode_texture(pak.get_entry_bytes("textures/bronze_albedo.tex")?)?,
            decode_texture(pak.get_entry_bytes("textures/bronze_normal.tex")?)?,
        ))
    } else {
        None
    };

    let xinput = load_xinput_get_state();
    let clock = QpcClock::new();
    let mut cam = CameraParams::default();
    let mut last_t = clock.now_ticks();
    let mut title_timer_ms = 0.0f64;
    let mut fps_accum_ms = 0.0f64;
    let mut fps_frames = 0u32;
    let mut display_fps = 60.0f64;
    let mut burst_msg = String::new();
    let mut cur_w = 1280u32;
    let mut cur_h = 720u32;

    println!("LayerBench Interactive 3D Window active.");
    println!(
        "Controls: WASD/Arrows = orbit, Q/E = zoom, Space = pause/resume, R = stress burst, Esc = quit"
    );

    while INTERACTIVE_RUNNING.load(Ordering::SeqCst) {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if !INTERACTIVE_RUNNING.load(Ordering::SeqCst) {
            break;
        }

        let now_t = clock.now_ticks();
        let dt_ms = clock.elapsed_ms(last_t, now_t).clamp(0.1, 100.0);
        let dt = (dt_ms / 1000.0) as f32;
        last_t = now_t;

        // Keyboard orbit / zoom
        let down = |vk: usize| unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
        if down(VK_A) || down(VK_LEFT) {
            cam.yaw -= 1.4 * dt;
        }
        if down(VK_D) || down(VK_RIGHT) {
            cam.yaw += 1.4 * dt;
        }
        if down(VK_W) || down(VK_UP) {
            cam.pitch = (cam.pitch + 1.0 * dt).min(1.35);
        }
        if down(VK_S) || down(VK_DOWN) {
            cam.pitch = (cam.pitch - 1.0 * dt).max(0.08);
        }
        if down(VK_Q) {
            cam.distance = (cam.distance + 4.0 * dt).min(20.0);
        }
        if down(VK_E) {
            cam.distance = (cam.distance - 4.0 * dt).max(3.5);
        }

        // XInput controller orbit / zoom (slot 0)
        if let Some((_, xget)) = xinput {
            let mut xs = XINPUT_STATE::default();
            if unsafe { xget(0, &mut xs) } == 0 {
                let lx = xs.Gamepad.sThumbLX as f32 / 32768.0;
                let ly = xs.Gamepad.sThumbLY as f32 / 32768.0;
                if lx.abs() > 0.18 {
                    cam.yaw += lx * 1.8 * dt;
                }
                if ly.abs() > 0.18 {
                    cam.pitch = (cam.pitch + ly * 1.2 * dt).clamp(0.08, 1.35);
                }
                let zoom =
                    (xs.Gamepad.bLeftTrigger as f32 - xs.Gamepad.bRightTrigger as f32) / 255.0;
                if zoom.abs() > 0.08 {
                    cam.distance = (cam.distance + zoom * 5.0 * dt).clamp(3.5, 20.0);
                }
            }
        }

        if !INTERACTIVE_PAUSED.load(Ordering::SeqCst) {
            cam.anim_time += dt;
        }

        // On-demand edge-case burst (`R`)
        if INTERACTIVE_BURST_REQ.swap(false, Ordering::SeqCst) {
            let (s_res, _, _) = sync::run_suite();
            let v_res = veh::run_suite();
            let a_ok = run_spatial_audio_engine(&pak, 25)
                .map(|m| m.nan_or_inf_count == 0 && m.underruns == 0)
                .unwrap_or(false);
            burst_msg = format!(
                " | Burst: sync={} veh={} audio={}",
                if s_res.passed { "OK" } else { "ERR" },
                if v_res.passed { "OK" } else { "ERR" },
                if a_ok { "OK" } else { "ERR" }
            );
            println!(
                "[Burst] sync={:.1}ms ({}) | veh={:.1}ms ({}) | audio={}",
                s_res.duration_ms, s_res.passed, v_res.duration_ms, v_res.passed, a_ok
            );
        }

        let new_w = INTERACTIVE_W.load(Ordering::SeqCst);
        let new_h = INTERACTIVE_H.load(Ordering::SeqCst);
        if new_w != cur_w || new_h != cur_h {
            cur_w = new_w;
            cur_h = new_h;
            if let Some(ref mut r) = d3d_renderer {
                let _ = r.resize_interactive(cur_w, cur_h);
            }
        }

        if let Some(ref mut r) = d3d_renderer {
            if r.render_interactive_frame(&cam).is_err() {
                unsafe { Sleep(16) };
            }
        } else if let Some((ref mesh, ref ca, ref cn, ref ba, ref bn)) = fallback_assets {
            let rw = cur_w.clamp(160, 640);
            let rh = cur_h.clamp(90, 360);
            let textures = SceneTextures {
                courtyard_albedo: ca,
                courtyard_normal: cn,
                bronze_albedo: ba,
                bronze_normal: bn,
            };
            let rgba = render_reference_scene(rw, rh, mesh, &textures, &cam);
            present_gdi_fallback(hwnd, cur_w, cur_h, rw, rh, &rgba);
        }

        fps_accum_ms += dt_ms;
        fps_frames += 1;
        title_timer_ms += dt_ms;
        if title_timer_ms >= 250.0 {
            if fps_accum_ms > 0.0 {
                display_fps = (fps_frames as f64) * 1000.0 / fps_accum_ms;
            }
            let (vram_used, vram_budget) = d3d_renderer
                .as_ref()
                .map(|r| r.query_vram_mb())
                .unwrap_or((0.0, 0.0));
            let paused_tag = if INTERACTIVE_PAUSED.load(Ordering::SeqCst) {
                " [PAUSED]"
            } else {
                ""
            };
            let backend_tag = if d3d_renderer.is_some() {
                "D3D12"
            } else {
                "GDI-SW"
            };
            let title_text = format!(
                "LayerBench [{backend_tag}]{paused_tag} | {display_fps:.1} FPS ({:.2} ms) | {cur_w}x{cur_h} | VRAM: {vram_used:.0}/{vram_budget:.0} MiB{burst_msg} | WASD/Space/R/Esc",
                1000.0 / display_fps.max(1.0)
            );
            let w_title = to_wide(&title_text);
            unsafe {
                SetWindowTextW(hwnd, w_title.as_ptr());
            }
            title_timer_ms = 0.0;
            fps_accum_ms = 0.0;
            fps_frames = 0;
        }
    }

    drop(d3d_renderer);
    unsafe {
        DestroyWindow(hwnd);
        UnregisterClassW(class_name.as_ptr(), hinst);
    }
    Ok(())
}

fn present_gdi_fallback(hwnd: HWND, dst_w: u32, dst_h: u32, src_w: u32, src_h: u32, rgba: &[u8]) {
    // Convert RGBA -> BGRA top-down for StretchDIBits
    let mut bgra = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        bgra.push(px[2]);
        bgra.push(px[1]);
        bgra.push(px[0]);
        bgra.push(px[3]);
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: src_w as i32,
            biHeight: -(src_h as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [0],
    };
    unsafe {
        let hdc = GetDC(hwnd);
        if !hdc.is_null() {
            StretchDIBits(
                hdc,
                0,
                0,
                dst_w as i32,
                dst_h as i32,
                0,
                0,
                src_w as i32,
                src_h as i32,
                bgra.as_ptr() as *const _,
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            ReleaseDC(hwnd, hdc);
        }
    }
}
