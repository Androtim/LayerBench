//! Suite 08 & Interactive Mode:
//! Win32 CreateWindowExW + message pump, 0x0 minimized survival, rapid resize storm,
//! XInput 4-slot GetState/SetState, Winsock2 TCP/UDP/non-blocking, closed-loop 60 FPS pacer,
//! and live `--interactive` 3D window.

use super::d3d12_scene::D3d12SceneRenderer;
use super::ffi::{
    AF_INET, AdjustWindowRectEx, BITMAPINFO, BITMAPINFOHEADER, BeginPaint,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CW_USEDEFAULT, CloseHandle, CreateWaitableTimerExW,
    CreateWindowExW, DIB_RGB_COLORS, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ERROR_DEVICE_NOT_CONNECTED, EndPaint, FD_SET, FIONBIO, GetAsyncKeyState, GetClientRect, GetDC,
    GetModuleHandleW, HWND, INVALID_SOCKET, IPPROTO_TCP, IPPROTO_UDP, IsIconic, LPARAM, LRESULT,
    LoadCursorW, MINMAXINFO, MSG, PAINTSTRUCT, PM_REMOVE, PeekMessageW, PostQuitMessage, QpcClock,
    RECT, RegisterClassExW, ReleaseDC, SOCK_DGRAM, SOCK_STREAM, SOCKADDR_IN, SOCKET, SOCKET_ERROR,
    SRCCOPY, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, SendMessageW, SetWaitableTimer, SetWindowPos, SetWindowTextW, ShowWindow, Sleep,
    StretchDIBits, TIMER_ALL_ACCESS, TIMEVAL, TranslateMessage, UnregisterClassW, VK_A, VK_D,
    VK_DOWN, VK_E, VK_ESCAPE, VK_LEFT, VK_Q, VK_R, VK_RIGHT, VK_S, VK_SPACE, VK_UP, VK_W, WM_CLOSE,
    WM_DESTROY, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_PAINT, WM_SIZE, WM_USER,
    WNDCLASSEXW, WPARAM, WS_OVERLAPPEDWINDOW, WS_VISIBLE, WSACleanup, WSADATA, WSAEWOULDBLOCK,
    WSAGetLastError, WSAStartup, WaitForSingleObject, XINPUT_STATE, XINPUT_VIBRATION, accept, bind,
    closesocket, connect, getsockname, ioctlsocket, listen, load_xinput_get_state,
    load_xinput_set_state, recv, recvfrom, select, send, sendto, socket, to_wide,
};
use super::{sync, veh};
use crate::audio::run_spatial_audio_engine;
use crate::json::JsonValue;
use crate::math::Mat4;
use crate::pak::{decode_mesh_bundle, decode_texture, ensure_and_verify_pak};
use crate::platform::{CheckRecorder, SuiteResult};
use crate::scene::{CameraParams, SceneTextures, build_frame_constants, render_reference_scene};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static PROBE_LAST_W: AtomicU32 = AtomicU32::new(0);
static PROBE_LAST_H: AtomicU32 = AtomicU32::new(0);
static PROBE_MINIMIZED_SEEN: AtomicBool = AtomicBool::new(false);
static PROBE_DESTROYED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn probe_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            if lparam != 0 {
                let mmi = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                mmi.ptMaxTrackSize.x = 4096;
                mmi.ptMaxTrackSize.y = 4096;
            }
            0
        }
        WM_SIZE => {
            let w = (lparam & 0xFFFF) as u32;
            let h = ((lparam >> 16) & 0xFFFF) as u32;
            PROBE_LAST_W.store(w, Ordering::SeqCst);
            PROBE_LAST_H.store(h, Ordering::SeqCst);
            if w == 0 && h == 0 {
                PROBE_MINIMIZED_SEEN.store(true, Ordering::SeqCst);
            }
            0
        }
        m if m == WM_USER + 1 => (wparam as isize).wrapping_add(lparam),
        WM_DESTROY => {
            PROBE_DESTROYED.store(true, Ordering::SeqCst);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

struct ProbeWindow {
    hwnd: HWND,
    class_name: Vec<u16>,
    hinst: super::ffi::HINSTANCE,
}

impl ProbeWindow {
    fn create(width: i32, height: i32) -> Result<Self, String> {
        PROBE_LAST_W.store(0, Ordering::SeqCst);
        PROBE_LAST_H.store(0, Ordering::SeqCst);
        PROBE_MINIMIZED_SEEN.store(false, Ordering::SeqCst);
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
        let (ow, oh) = adjust_window_outer_size(width, height);
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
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
        unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        pump_messages_briefly();
        Ok(Self {
            hwnd,
            class_name,
            hinst,
        })
    }
}

impl Drop for ProbeWindow {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
            pump_messages_briefly();
        }
        unsafe {
            UnregisterClassW(self.class_name.as_ptr(), self.hinst);
        }
    }
}

struct WsaGuard(bool);
impl Drop for WsaGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                WSACleanup();
            }
        }
    }
}

pub fn run_suite(torture: bool) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let mut rec = CheckRecorder::with_capacity(9);

    // Hold a probe window across checks 1..3 cleanly
    let win_opt = ProbeWindow::create(1280, 720);

    // 1. CreateWindowExW + message pump responsiveness
    rec.record(
        "win32_create_message_pump",
        "CreateWindowExW & Message Pump Responsiveness",
        || {
            let win = win_opt.as_ref().map_err(|e| e.clone())?;
            let sz = get_client_size(win.hwnd);
            let echo = unsafe { SendMessageW(win.hwnd, WM_USER + 1, 0x1000, 0x0234) };
            pump_messages_briefly();
            if sz != (1280, 720) || echo != 0x1234 {
                return Err(format!(
                    "Window init/echo mismatch: size={sz:?}, echo=0x{echo:x}"
                ));
            }
            Ok(format!("1280x720 created, WM_USER echo=0x{echo:x}"))
        },
    );

    // 2. 0x0 minimized window survival (SW_MINIMIZE + divide-by-zero safety)
    rec.record(
        "win32_minimized_0x0_survival",
        "0x0 Minimized Window Survival (0 Div-By-Zero)",
        || {
            let win = win_opt.as_ref().map_err(|e| e.clone())?;
            unsafe { ShowWindow(win.hwnd, SW_MINIMIZE) };
            pump_messages_briefly();
            let min_sz = get_client_size(win.hwnd);
            let iconic = unsafe { IsIconic(win.hwnd) } != 0;
            let fc = build_frame_constants(min_sz.0, min_sz.1, &CameraParams::default(), Mat4::IDENTITY);
            let finite_ok = fc.view_proj.iter().all(|v| v.is_finite())
                && fc.render_params.iter().all(|v| v.is_finite());

            unsafe { ShowWindow(win.hwnd, SW_RESTORE) };
            pump_messages_briefly();
            let restored = get_client_size(win.hwnd);

            if (!iconic && min_sz != (0, 0)) || !finite_ok || restored != (1280, 720) {
                return Err(format!(
                    "Minimized survival issue: min={min_sz:?}, iconic={iconic}, finite={finite_ok}, restored={restored:?}"
                ));
            }
            Ok(format!(
                "min={min_sz:?} (iconic={iconic}, wm_size_0x0={}) -> restored {restored:?}",
                PROBE_MINIMIZED_SEEN.load(Ordering::SeqCst)
            ))
        },
    );

    // 3. Rapid multi-size resize storm
    let mut resize_ok = false;
    rec.record(
        "win32_rapid_resize_storm",
        "Rapid Multi-Size Resize Storm (to 1080p & back)",
        || {
            let win = win_opt.as_ref().map_err(|e| e.clone())?;
            let sequence = [
                (1280, 720),
                (960, 540),
                (640, 360),
                (1920, 1080),
                (1280, 720),
            ];
            let rounds = if torture { 3usize } else { 1usize };
            for _ in 0..rounds {
                for &(w, h) in &sequence {
                    let (ow, oh) = adjust_window_outer_size(w, h);
                    unsafe {
                        SetWindowPos(
                            win.hwnd,
                            ptr::null_mut(),
                            0,
                            0,
                            ow,
                            oh,
                            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    pump_messages_briefly();
                    let cur = get_client_size(win.hwnd);
                    if cur != (w as u32, h as u32) {
                        return Err(format!("Resize target ({w},{h}) gave {cur:?}"));
                    }
                }
            }
            resize_ok = true;
            Ok(format!(
                "{} resize transitions verified (640x360..1920x1080)",
                sequence.len() * rounds
            ))
        },
    );
    drop(win_opt);

    // 4. XInputGetState 4-slot poll (0..3)
    let mut xinput_dll = "unavailable";
    let mut xinput_connected = 0u32;
    rec.record(
        "xinput_4_slot_poll",
        "XInputGetState 4-Slot Poll (0..3)",
        || {
            let Some((dll, get_state)) = load_xinput_get_state() else {
                return Err("No xinput DLL available".to_string());
            };
            xinput_dll = dll;
            let mut connected = 0u32;
            for slot in 0..4u32 {
                let mut st = XINPUT_STATE::default();
                let res = unsafe { get_state(slot, &mut st) };
                if res == 0 {
                    connected += 1;
                } else if res != ERROR_DEVICE_NOT_CONNECTED {
                    return Err(format!(
                        "XInputGetState(slot {slot}) unexpected error {res}"
                    ));
                }
            }
            xinput_connected = connected;
            Ok(format!("{dll}: 4 slots polled ({connected} connected)"))
        },
    );

    // 5. XInputSetState rumble safety check
    rec.record(
        "xinput_set_state_rumble_safety",
        "XInputSetState Rumble Safety Check",
        || {
            let Some((dll, set_state)) = load_xinput_set_state() else {
                return Err("XInputSetState unavailable".to_string());
            };
            let vib = XINPUT_VIBRATION {
                wLeftMotorSpeed: 0,
                wRightMotorSpeed: 0,
            };
            for slot in 0..4u32 {
                let res = unsafe { set_state(slot, &vib) };
                if res != 0 && res != ERROR_DEVICE_NOT_CONNECTED {
                    return Err(format!("XInputSetState(slot {slot}) error {res}"));
                }
            }
            Ok(format!("{dll}: 4 slots zero-rumble safe"))
        },
    );

    let mut wsa = WSADATA::default();
    let wsa_ok = unsafe { WSAStartup(0x0202, &mut wsa) } == 0;
    let _wsa_guard = WsaGuard(wsa_ok);

    // 6. Winsock2 loopback TCP round-trip echo
    let mut ws2_tcp_ok = false;
    rec.record(
        "winsock2_tcp_loopback",
        "Winsock2 Loopback (127.0.0.1) TCP Echo",
        || {
            if !wsa_ok {
                return Err("WSAStartup failed".to_string());
            }
            ws2_tcp_ok = test_winsock2_tcp_loopback()?;
            if !ws2_tcp_ok {
                return Err("Winsock2 TCP loopback payload mismatch".to_string());
            }
            Ok("127.0.0.1 TCP 64-byte roundtrip exact".to_string())
        },
    );

    // 7. Winsock2 loopback UDP round-trip echo
    rec.record(
        "winsock2_udp_loopback",
        "Winsock2 Loopback (127.0.0.1) UDP Echo",
        || {
            if !wsa_ok {
                return Err("WSAStartup failed".to_string());
            }
            test_winsock2_udp_loopback()?;
            Ok("127.0.0.1 UDP 64-byte datagram echo exact".to_string())
        },
    );

    // 8. Winsock2 invalid / unroutable non-blocking error handling (0 hangs)
    rec.record(
        "winsock2_nonblocking_error_safety",
        "Winsock2 Non-Blocking Error Handling (0 Hangs)",
        || {
            if !wsa_ok {
                return Err("WSAStartup failed".to_string());
            }
            test_winsock2_nonblocking_safety(&clock)
        },
    );

    // 9. Closed-loop 60 FPS frame-pacer (avg, 1% low, 0.1% low, jitter < 4%)
    let pacer_frames = if torture { 180usize } else { 90usize };
    let mut pacer = PacerMetrics::default();
    rec.record(
        "frame_pacer_60fps_jitter",
        "Closed-Loop 60 FPS Pacer (Jitter < 4%)",
        || {
            pacer = run_closed_loop_pacer(&clock, pacer_frames);
            if pacer.avg_fps < 55.0
                || pacer.avg_fps > 65.0
                || pacer.jitter_pct >= 4.0
                || pacer.max_frame_ms > 250.0
            {
                return Err(format!(
                    "Pacer out of spec: avg={:.2} FPS, jitter={:.2}%, max={:.2}ms",
                    pacer.avg_fps, pacer.jitter_pct, pacer.max_frame_ms
                ));
            }
            Ok(format!(
                "{} frames: avg={:.2} FPS, 1%={:.2}, 0.1%={:.2}, jitter={:.2}%",
                pacer.frames,
                pacer.avg_fps,
                pacer.one_pct_low_fps,
                pacer.point_one_pct_low_fps,
                pacer.jitter_pct
            ))
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();

    let mut details = JsonValue::object();
    details.push_field("window_resize_ok", JsonValue::from(resize_ok));
    details.push_field("xinput_dll", JsonValue::from(xinput_dll));
    details.push_field("xinput_connected_slots", JsonValue::from(xinput_connected));
    details.push_field("winsock2_loopback_ok", JsonValue::from(ws2_tcp_ok));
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

    let summary = if passed {
        format!(
            "Resize/0x0 OK, WS2 TCP+UDP OK, {:.1} FPS (jitter={:.2}%), {}/{} checks OK",
            pacer.avg_fps,
            pacer.jitter_pct,
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    SuiteResult {
        id: "08_input_window_pacing",
        name: "Window, XInput, Winsock2 & 60 FPS Pacer",
        passed,
        duration_ms: elapsed_ms,
        summary,
        checks: rec.checks,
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

fn loopback_addr(port_be: u16) -> SOCKADDR_IN {
    SOCKADDR_IN {
        sin_family: AF_INET as u16,
        sin_port: port_be,
        sin_addr: u32::from_be_bytes([127, 0, 0, 1]).to_be(),
        sin_zero: [0; 8],
    }
}

fn test_winsock2_tcp_loopback() -> Result<bool, String> {
    let listener = SocketGuard(unsafe { socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) });
    if listener.0 == INVALID_SOCKET {
        return Err("Winsock2 TCP listener socket failed".to_string());
    }
    let addr_len = std::mem::size_of::<SOCKADDR_IN>() as i32;
    let bind_addr = loopback_addr(0);
    if unsafe { bind(listener.0, &bind_addr, addr_len) } == SOCKET_ERROR {
        return Err("Winsock2 TCP bind failed".to_string());
    }
    if unsafe { listen(listener.0, 1) } == SOCKET_ERROR {
        return Err("Winsock2 TCP listen failed".to_string());
    }
    let mut bound_addr = SOCKADDR_IN::default();
    let mut bound_len = addr_len;
    if unsafe { getsockname(listener.0, &mut bound_addr, &mut bound_len) } == SOCKET_ERROR {
        return Err("Winsock2 getsockname failed".to_string());
    }
    let client = SocketGuard(unsafe { socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) });
    if client.0 == INVALID_SOCKET {
        return Err("Winsock2 TCP client failed".to_string());
    }
    if unsafe { connect(client.0, &bound_addr, addr_len) } == SOCKET_ERROR {
        return Err("Winsock2 TCP loopback connect failed".to_string());
    }
    let mut peer_addr = SOCKADDR_IN::default();
    let mut peer_len = addr_len;
    let accepted = SocketGuard(unsafe { accept(listener.0, &mut peer_addr, &mut peer_len) });
    if accepted.0 == INVALID_SOCKET {
        return Err("Winsock2 TCP accept failed".to_string());
    }
    let payload = b"LAYERBENCH_WS2_LOOPBACK_CONFORMANCE_PAYLOAD_64_BYTES_VERIFIED_OK";
    if unsafe { send(client.0, payload.as_ptr(), payload.len() as i32, 0) } != payload.len() as i32
    {
        return Err("Winsock2 TCP send failed".to_string());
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
            return Err("Winsock2 TCP recv failed".to_string());
        }
        got += n as usize;
    }
    Ok(&recv_buf == payload)
}

fn test_winsock2_udp_loopback() -> Result<(), String> {
    let rx = SocketGuard(unsafe { socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP) });
    let tx = SocketGuard(unsafe { socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP) });
    if rx.0 == INVALID_SOCKET || tx.0 == INVALID_SOCKET {
        return Err("Winsock2 UDP socket creation failed".to_string());
    }
    let addr_len = std::mem::size_of::<SOCKADDR_IN>() as i32;
    let bind_addr = loopback_addr(0);
    if unsafe { bind(rx.0, &bind_addr, addr_len) } == SOCKET_ERROR {
        return Err("Winsock2 UDP bind failed".to_string());
    }
    let mut rx_addr = SOCKADDR_IN::default();
    let mut rx_len = addr_len;
    if unsafe { getsockname(rx.0, &mut rx_addr, &mut rx_len) } == SOCKET_ERROR {
        return Err("Winsock2 UDP getsockname failed".to_string());
    }
    let payload = b"LAYERBENCH_WS2_UDP_LOOPBACK_DATAGRAM_ROUNDTRIP_PAYLOAD_64_BYTES!";
    let sent = unsafe {
        sendto(
            tx.0,
            payload.as_ptr(),
            payload.len() as i32,
            0,
            &rx_addr,
            addr_len,
        )
    };
    if sent != payload.len() as i32 {
        return Err(format!("Winsock2 sendto failed ({})", unsafe {
            WSAGetLastError()
        }));
    }
    let mut buf = [0u8; 64];
    let mut from = SOCKADDR_IN::default();
    let mut from_len = addr_len;
    let got = unsafe {
        recvfrom(
            rx.0,
            buf.as_mut_ptr(),
            buf.len() as i32,
            0,
            &mut from,
            &mut from_len,
        )
    };
    if got != payload.len() as i32 || &buf != payload {
        return Err(format!("Winsock2 UDP recvfrom mismatch: got={got}"));
    }
    Ok(())
}

fn test_winsock2_nonblocking_safety(clock: &QpcClock) -> Result<String, String> {
    let t0 = clock.now_ticks();
    // 1. Empty non-blocking UDP recvfrom must return WSAEWOULDBLOCK immediately
    let udp = SocketGuard(unsafe { socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP) });
    if udp.0 == INVALID_SOCKET {
        return Err("Non-blocking UDP socket failed".to_string());
    }
    let mut nb: u32 = 1;
    if unsafe { ioctlsocket(udp.0, FIONBIO, &mut nb) } == SOCKET_ERROR {
        return Err("ioctlsocket(FIONBIO) failed".to_string());
    }
    let addr_len = std::mem::size_of::<SOCKADDR_IN>() as i32;
    let bind_addr = loopback_addr(0);
    if unsafe { bind(udp.0, &bind_addr, addr_len) } == SOCKET_ERROR {
        return Err("Non-blocking UDP bind failed".to_string());
    }
    let mut buf = [0u8; 32];
    let mut from = SOCKADDR_IN::default();
    let mut from_len = addr_len;
    let r = unsafe { recvfrom(udp.0, buf.as_mut_ptr(), 32, 0, &mut from, &mut from_len) };
    let r_err = unsafe { WSAGetLastError() };
    if r != SOCKET_ERROR || r_err != WSAEWOULDBLOCK {
        return Err(format!(
            "Expected WSAEWOULDBLOCK(10035), got r={r}, err={r_err}"
        ));
    }

    // 2. Non-blocking TCP connect to closed ephemeral loopback port + bounded select()
    let closed_port_addr = {
        let probe = SocketGuard(unsafe { socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) });
        let mut sa = loopback_addr(0);
        if probe.0 != INVALID_SOCKET && unsafe { bind(probe.0, &sa, addr_len) } != SOCKET_ERROR {
            let mut l = addr_len;
            unsafe { getsockname(probe.0, &mut sa, &mut l) };
        }
        sa
    };
    let tcp = SocketGuard(unsafe { socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) });
    let mut nb2: u32 = 1;
    unsafe { ioctlsocket(tcp.0, FIONBIO, &mut nb2) };
    let conn_res = unsafe { connect(tcp.0, &closed_port_addr, addr_len) };
    let conn_err = if conn_res == SOCKET_ERROR {
        unsafe { WSAGetLastError() }
    } else {
        0
    };
    let mut except_fds = FD_SET {
        fd_count: 1,
        ..FD_SET::default()
    };
    except_fds.fd_array[0] = tcp.0;
    let tv = TIMEVAL {
        tv_sec: 0,
        tv_usec: 30_000,
    };
    let sel = unsafe { select(0, ptr::null_mut(), ptr::null_mut(), &mut except_fds, &tv) };
    let ms = clock.elapsed_ms(t0, clock.now_ticks());
    if ms > 250.0 || sel < 0 {
        return Err(format!(
            "Non-blocking connect/select stalled: {ms:.1}ms, sel={sel}"
        ));
    }
    Ok(format!(
        "UDP=WSAEWOULDBLOCK({r_err}), closed TCP err={conn_err}, select={sel} in {ms:.1}ms"
    ))
}

#[derive(Default)]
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
            let (s_res, _, _) = sync::run_suite(false);
            let v_res = veh::run_suite(false);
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
