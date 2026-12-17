//! Suite 08 & Interactive Mode:
//! Win32 CreateWindowExW + message pump, 0x0 minimized survival, rapid resize storm,
//! XInput 4-slot GetState/SetState, Winsock2 TCP/UDP/non-blocking, closed-loop 60 FPS pacer,
//! and live `--interactive` 3D window.

use super::d3d12_v3::D3d12LabRenderer;
use super::ffi::{
    AF_INET, AdjustWindowRectEx, BITMAPINFO, BITMAPINFOHEADER, BeginPaint,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CW_USEDEFAULT, CloseHandle, CreateWaitableTimerExW,
    CreateWindowExW, DIB_RGB_COLORS, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ERROR_DEVICE_NOT_CONNECTED, EndPaint, FD_SET, FIONBIO, GetAsyncKeyState, GetClientRect, GetDC,
    GetModuleHandleW, GetSystemMetrics, HWND, INVALID_SOCKET, IPPROTO_TCP, IPPROTO_UDP, IsIconic,
    LPARAM, LRESULT, LoadCursorW, MINMAXINFO, MSG, PAINTSTRUCT, PM_REMOVE, PeekMessageW,
    PostQuitMessage, QpcClock, RECT, RegisterClassExW, ReleaseDC, SM_CXSCREEN, SM_CYSCREEN,
    SOCK_DGRAM, SOCK_STREAM, SOCKADDR_IN, SOCKET, SOCKET_ERROR, SPI_GETWORKAREA, SRCCOPY,
    SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    SendMessageW, SetWaitableTimer, SetWindowPos, SetWindowTextW, ShowWindow, Sleep, StretchDIBits,
    SystemParametersInfoW, TIMER_ALL_ACCESS, TIMEVAL, TranslateMessage, UnregisterClassW, VK_1,
    VK_2, VK_3, VK_4, VK_A, VK_D, VK_DOWN, VK_E, VK_ESCAPE, VK_F1, VK_LEFT, VK_Q, VK_R, VK_RETURN,
    VK_RIGHT, VK_S, VK_SPACE, VK_TAB, VK_UP, VK_W, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SIZE, WM_USER, WNDCLASSEXW, WPARAM, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE, WSACleanup, WSADATA, WSAEWOULDBLOCK, WSAGetLastError, WSAStartup,
    WaitForSingleObject, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
    XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
    XINPUT_GAMEPAD_DPAD_UP, XINPUT_STATE, XINPUT_VIBRATION, accept, bind, closesocket, connect,
    getsockname, ioctlsocket, listen, load_xinput_get_state, load_xinput_set_state, recv, recvfrom,
    select, send, sendto, socket, to_wide,
};
use super::vfs::LiveIocpStreamWorker;
use super::{veh, vfs};
use crate::audio::LiveSpatialAudioHandle;
use crate::hud::{
    HudState, composite_hud_over_rgba, compute_hud_layout, handle_hud_mouse_click,
    handle_hud_mouse_move, render_hud_overlay_rgba,
};
use crate::json::JsonValue;
use crate::lab::{
    BurstStatusSnapshot, HudAction, HudItem, LabSettings, LiveCpuWorkerPool, ResolutionPreset,
    TelemetrySnapshot, WorkloadPreset, compute_fps_percentiles,
};
use crate::math::Mat4;
use crate::pak::{decode_mesh_bundle, decode_texture, ensure_and_verify_pak};
use crate::platform::{CheckRecorder, SuiteResult};
use crate::scene::{CameraParams, SceneTextures, build_frame_constants, render_reference_scene};
use std::collections::VecDeque;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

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

pub fn run_suite(pak_path: &Path, torture: bool) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let mut rec = CheckRecorder::with_capacity(11);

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

    // 10. Live Stress-Lab settings mutation storm (720p..4K resize, VRAM pressure, CPU pool, Auto-DRS)
    rec.record(
        "live_settings_mutation_storm",
        "Live Settings Mutation (720p..4K, VRAM, CPU, Auto-DRS)",
        || {
            let pak = ensure_and_verify_pak(pak_path)?;
            let mut r = D3d12LabRenderer::new_offscreen(&pak, 1280, 720)?;
            let mut s = LabSettings {
                rt_supported: r.rt_supported(),
                rt_tier: r.rt_tier(),
                ..Default::default()
            };

            for res in ResolutionPreset::ALL {
                let (w, h) = res.dimensions();
                r.resize_offscreen(w, h)?;
                s.resolution = res;
                let _ = r.render_offscreen_frame(&CameraParams::default(), &s, None, false)?;
            }

            let injected = r.set_vram_pressure_mb(256);
            let released = r.set_vram_pressure_mb(0);
            if injected < 256 || released != 0 {
                return Err(format!(
                    "VRAM pressure inject/release mismatch: in={injected}, out={released}"
                ));
            }

            let mut pool = LiveCpuWorkerPool::new(2);
            pool.set_worker_count(6);
            let live_audio = LiveSpatialAudioHandle::start(&pak, 4)?;
            live_audio.set_voices(16);
            live_audio.set_voices(0);
            pool.set_worker_count(1);

            s.auto_drs = true;
            s.update_auto_drs(22.0);
            let down = s.effective_scale_pct();
            s.update_auto_drs(5.0);
            s.update_auto_drs(5.0);
            let up = s.effective_scale_pct();
            if down >= 100 || up <= down {
                return Err(format!(
                    "Auto-DRS failed to adapt cleanly: {down}% -> {up}%"
                ));
            }
            if r.device_removed_reason() != 0 {
                return Err("Device removed during live mutation storm".to_string());
            }
            Ok(format!(
                "720p..4K resize OK, VRAM +{injected}->0 MiB, DRS {down}%->{up}%, CPU/Audio live OK"
            ))
        },
    );

    // 11. Interactive HUD layout, hit-testing & navigation check across all 4 resolutions
    rec.record(
        "interactive_hud_navigation_hit_test",
        "HUD Layout, Mouse Hit-Test & Nav (720p..4K)",
        || {
            let mut settings = LabSettings::default();
            let mut hud = HudState::default();
            for res in ResolutionPreset::ALL {
                let (w, h) = res.dimensions();
                let layout = compute_hud_layout(w, h);
                if layout.panel_rect.intersects(layout.telemetry_rect) {
                    return Err(format!("HUD panels overlapped at {w}x{h}"));
                }
                for pair in layout.rows.windows(2) {
                    if pair[0].row_rect.intersects(pair[1].row_rect) {
                        return Err(format!("HUD rows overlapped at {w}x{h}"));
                    }
                }
            }
            let layout_1080 = compute_hud_layout(1920, 1080);
            for idx in 0..HudItem::COUNT {
                let row = &layout_1080.rows[idx];
                let cx = if row.inc_rect.w > 0 {
                    row.inc_rect.x + row.inc_rect.w / 2
                } else {
                    row.row_rect.x + 24
                };
                let cy = row.row_rect.y + row.row_rect.h / 2;
                let (consumed, _) =
                    handle_hud_mouse_click(&layout_1080, &mut hud, &mut settings, cx, cy);
                if !consumed {
                    return Err(format!("HUD row {idx} click was not consumed"));
                }
            }
            hud.move_selection(1);
            hud.move_selection(-1);
            Ok(format!(
                "{} HUD rows hit-tested across 720p/1080p/1440p/4K (0 overlaps)",
                HudItem::COUNT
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
// Interactive Live 3D Stress-Lab Window (`LayerBench.exe --interactive`)
// ============================================================================

#[derive(Clone, Copy, Debug)]
enum PendingKeyEvent {
    ToggleHud,
    MoveSel(i32),
    StepSel(i32),
    ActivateSel,
    SetRes(ResolutionPreset),
}

static INTERACTIVE_RUNNING: AtomicBool = AtomicBool::new(true);
static INTERACTIVE_PAUSED: AtomicBool = AtomicBool::new(false);
static INTERACTIVE_BURST_REQ: AtomicBool = AtomicBool::new(false);
static INTERACTIVE_RMB_DOWN: AtomicBool = AtomicBool::new(false);
static INTERACTIVE_WHEEL_DELTA: AtomicI32 = AtomicI32::new(0);
static INTERACTIVE_SWAP_W: AtomicU32 = AtomicU32::new(1280);
static INTERACTIVE_SWAP_H: AtomicU32 = AtomicU32::new(720);
static INTERACTIVE_MOUSE_X: AtomicI32 = AtomicI32::new(0);
static INTERACTIVE_MOUSE_Y: AtomicI32 = AtomicI32::new(0);

static INTERACTIVE_EVENTS: Mutex<VecDeque<InteractiveInputEvent>> = Mutex::new(VecDeque::new());

#[derive(Clone, Copy, Debug)]
enum InteractiveInputEvent {
    Key(PendingKeyEvent),
    MouseClick(i32, i32),
    MouseMove(i32, i32),
}

fn push_input_event(ev: InteractiveInputEvent) {
    if let Ok(mut q) = INTERACTIVE_EVENTS.lock()
        && q.len() < 128
    {
        q.push_back(ev);
    }
}

unsafe extern "system" fn interactive_wnd_proc(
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
            if w > 0 && h > 0 {
                INTERACTIVE_SWAP_W.store(w, Ordering::SeqCst);
                INTERACTIVE_SWAP_H.store(h, Ordering::SeqCst);
            }
            0
        }
        WM_MOUSEMOVE => {
            let mx = (lparam & 0xFFFF) as i16 as i32;
            let my = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            INTERACTIVE_MOUSE_X.store(mx, Ordering::Relaxed);
            INTERACTIVE_MOUSE_Y.store(my, Ordering::Relaxed);
            push_input_event(InteractiveInputEvent::MouseMove(mx, my));
            0
        }
        WM_LBUTTONDOWN => {
            let mx = (lparam & 0xFFFF) as i16 as i32;
            let my = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            push_input_event(InteractiveInputEvent::MouseClick(mx, my));
            0
        }
        WM_RBUTTONDOWN => {
            INTERACTIVE_RMB_DOWN.store(true, Ordering::SeqCst);
            let mx = (lparam & 0xFFFF) as i16 as i32;
            let my = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            INTERACTIVE_MOUSE_X.store(mx, Ordering::Relaxed);
            INTERACTIVE_MOUSE_Y.store(my, Ordering::Relaxed);
            0
        }
        WM_RBUTTONUP => {
            INTERACTIVE_RMB_DOWN.store(false, Ordering::SeqCst);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
            INTERACTIVE_WHEEL_DELTA.fetch_add(delta, Ordering::SeqCst);
            0
        }
        WM_KEYDOWN => {
            let repeated = (lparam & (1 << 30)) != 0;
            if wparam == VK_UP {
                push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::MoveSel(-1)));
            } else if wparam == VK_DOWN {
                push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::MoveSel(1)));
            } else if wparam == VK_LEFT {
                push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::StepSel(-1)));
            } else if wparam == VK_RIGHT {
                push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::StepSel(1)));
            } else if !repeated {
                if wparam == VK_TAB || wparam == VK_F1 {
                    push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::ToggleHud));
                } else if wparam == VK_RETURN {
                    push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::ActivateSel));
                } else if wparam == VK_1 {
                    push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::SetRes(
                        ResolutionPreset::Res720p,
                    )));
                } else if wparam == VK_2 {
                    push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::SetRes(
                        ResolutionPreset::Res1080p,
                    )));
                } else if wparam == VK_3 {
                    push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::SetRes(
                        ResolutionPreset::Res1440p,
                    )));
                } else if wparam == VK_4 {
                    push_input_event(InteractiveInputEvent::Key(PendingKeyEvent::SetRes(
                        ResolutionPreset::Res4k,
                    )));
                } else if wparam == VK_SPACE {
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

fn desktop_work_area() -> (u32, u32) {
    let mut rc = RECT::default();
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rc as *mut _ as *mut _, 0) };
    if ok != 0 && rc.right > rc.left && rc.bottom > rc.top {
        return ((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32);
    }
    let sx = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1280) as u32;
    let sy = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(720) as u32;
    (sx, sy)
}

fn fitted_window_client_size(target_w: u32, target_h: u32) -> (u32, u32) {
    let (work_w, work_h) = desktop_work_area();
    let max_cw = work_w.saturating_sub(48).max(640);
    let max_ch = work_h.saturating_sub(72).max(360);
    if target_w <= max_cw && target_h <= max_ch {
        return (target_w, target_h);
    }
    let scale_w = max_cw as f64 / target_w as f64;
    let scale_h = max_ch as f64 / target_h as f64;
    let scale = scale_w.min(scale_h);
    (
        ((target_w as f64 * scale).round() as u32).max(640),
        ((target_h as f64 * scale).round() as u32).max(360),
    )
}

pub fn run_interactive(pak_path: &Path, initial_settings: &LabSettings) -> Result<(), String> {
    let pak = ensure_and_verify_pak(pak_path)?;
    let mut settings = initial_settings.clone();
    let (init_rw, init_rh) = settings.resolution.dimensions();
    let (init_sw, init_sh) = fitted_window_client_size(init_rw, init_rh);

    INTERACTIVE_RUNNING.store(true, Ordering::SeqCst);
    INTERACTIVE_PAUSED.store(false, Ordering::SeqCst);
    INTERACTIVE_BURST_REQ.store(false, Ordering::SeqCst);
    INTERACTIVE_RMB_DOWN.store(false, Ordering::SeqCst);
    INTERACTIVE_WHEEL_DELTA.store(0, Ordering::SeqCst);
    INTERACTIVE_SWAP_W.store(init_sw, Ordering::SeqCst);
    INTERACTIVE_SWAP_H.store(init_sh, Ordering::SeqCst);
    if let Ok(mut q) = INTERACTIVE_EVENTS.lock() {
        q.clear();
    }

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let class_name = to_wide("LayerBenchInteractiveWndClass");
    let init_title = to_wide("LayerBench v0.4.0 | Adaptive Stress Lab | Initializing...");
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

    let (ow, oh) = adjust_window_outer_size(init_sw as i32, init_sh as i32);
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

    let mut d3d_renderer =
        D3d12LabRenderer::new_for_hwnd(&pak, hwnd, init_rw, init_rh, init_sw, init_sh).ok();
    if let Some(ref mut r) = d3d_renderer {
        settings.rt_supported = r.rt_supported();
        settings.rt_tier = r.rt_tier();
        settings.sanitize();
        if settings.vram_pressure_mb > 0 {
            settings.vram_pressure_mb = r.set_vram_pressure_mb(settings.vram_pressure_mb);
        }
    }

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

    let mut worker_pool = LiveCpuWorkerPool::new(settings.cpu_workers as usize);
    worker_pool.set_heavy_stress(settings.workload_preset == WorkloadPreset::Extreme);
    let mut iocp_worker: Option<LiveIocpStreamWorker> =
        if settings.workload_preset == WorkloadPreset::Extreme {
            LiveIocpStreamWorker::start(pak_path).ok()
        } else {
            None
        };
    let audio_handle = LiveSpatialAudioHandle::start(&pak, settings.audio_voices).ok();

    let xinput = load_xinput_get_state();
    let clock = QpcClock::new();
    let pacer_timer = unsafe {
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

    let mut cam = CameraParams::default();
    let mut hud = HudState::default();
    let burst_shared = Arc::new(Mutex::new(BurstStatusSnapshot::default()));
    let mut telemetry = TelemetrySnapshot {
        gpu_name: d3d_renderer.as_ref().map_or_else(
            || "GDI Software".to_string(),
            |r| r.adapter_name().to_string(),
        ),
        backend_tag: if d3d_renderer.is_some() {
            "D3D12".to_string()
        } else {
            "GDI-SW".to_string()
        },
        ..TelemetrySnapshot::default()
    };

    let mut hud_rgba: Vec<u8> = Vec::new();
    let mut hud_layout = compute_hud_layout(init_rw, init_rh);

    let mut last_t = clock.now_ticks();
    let mut next_cap_deadline = last_t as f64;
    let mut last_prev_rmb = false;
    let mut last_mx = 0i32;
    let mut last_my = 0i32;
    let mut prev_pad_buttons = 0u16;
    let mut frame_window: VecDeque<f64> = VecDeque::with_capacity(120);
    let mut hud_refresh_ms = 0.0f64;
    let mut title_timer_ms = 0.0f64;
    let mut applied_res = settings.resolution;
    let mut applied_vram = settings.vram_pressure_mb;
    let mut applied_workers = settings.cpu_workers;
    let mut applied_voices = settings.audio_voices;
    let mut applied_preset = settings.workload_preset;

    println!("LayerBench v0.4.0 | Adaptive Stress Lab active.");
    println!(
        "Controls: Tab/F1 = toggle HUD | Mouse / Up,Down,Left,Right,Enter = live edit | 1..4 = 720p/1080p/1440p/4K | WASD/QE/RMB = camera | Space = pause | R = burst | Esc = quit"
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

        frame_window.push_back(dt_ms);
        if frame_window.len() > 120 {
            frame_window.pop_front();
        }
        telemetry.push_frametime(dt_ms as f32);
        telemetry.frame_ms = dt_ms;
        telemetry.paused = INTERACTIVE_PAUSED.load(Ordering::SeqCst);

        let cur_sw = INTERACTIVE_SWAP_W.load(Ordering::SeqCst).max(64);
        let cur_sh = INTERACTIVE_SWAP_H.load(Ordering::SeqCst).max(64);
        let (target_rw, target_rh) = settings.resolution.dimensions();

        // Process queued mouse & keyboard HUD events
        let mut action_queue: Vec<HudAction> = Vec::new();
        if let Ok(mut q) = INTERACTIVE_EVENTS.lock() {
            while let Some(ev) = q.pop_front() {
                match ev {
                    InteractiveInputEvent::MouseMove(mx, my) => {
                        let hx = (mx * target_rw as i32) / cur_sw as i32;
                        let hy = (my * target_rh as i32) / cur_sh as i32;
                        handle_hud_mouse_move(&hud_layout, &mut hud, hx, hy);
                    }
                    InteractiveInputEvent::MouseClick(mx, my) => {
                        let hx = (mx * target_rw as i32) / cur_sw as i32;
                        let hy = (my * target_rh as i32) / cur_sh as i32;
                        let (_consumed, act) =
                            handle_hud_mouse_click(&hud_layout, &mut hud, &mut settings, hx, hy);
                        if act != HudAction::None {
                            action_queue.push(act);
                        }
                    }
                    InteractiveInputEvent::Key(ke) => match ke {
                        PendingKeyEvent::ToggleHud => {
                            hud.visible = !hud.visible;
                            hud.dirty = true;
                        }
                        PendingKeyEvent::MoveSel(d) if hud.visible => {
                            hud.move_selection(d);
                            hud.ensure_selected_visible(hud_layout.visible_rows);
                        }
                        PendingKeyEvent::StepSel(d) if hud.visible => {
                            let item = HudItem::from_index(hud.selected_idx);
                            let act = settings.apply_hud_step(item, d);
                            hud.dirty = true;
                            if act != HudAction::None {
                                action_queue.push(act);
                            }
                        }
                        PendingKeyEvent::ActivateSel if hud.visible => {
                            let item = HudItem::from_index(hud.selected_idx);
                            let act = settings.apply_hud_step(item, 1);
                            hud.dirty = true;
                            if act != HudAction::None {
                                action_queue.push(act);
                            }
                        }
                        PendingKeyEvent::SetRes(res) => {
                            settings.resolution = res;
                            hud.dirty = true;
                            action_queue.push(HudAction::SettingChanged);
                        }
                        _ => {}
                    },
                }
            }
        }

        // Keyboard camera controls (WASD+QE, plus Arrows when HUD is hidden)
        let down = |vk: usize| unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
        if down(VK_A) || (!hud.visible && down(VK_LEFT)) {
            cam.yaw -= 1.4 * dt;
        }
        if down(VK_D) || (!hud.visible && down(VK_RIGHT)) {
            cam.yaw += 1.4 * dt;
        }
        if down(VK_W) || (!hud.visible && down(VK_UP)) {
            cam.pitch = (cam.pitch + 1.0 * dt).min(1.35);
        }
        if down(VK_S) || (!hud.visible && down(VK_DOWN)) {
            cam.pitch = (cam.pitch - 1.0 * dt).max(0.08);
        }
        if down(VK_Q) {
            cam.distance = (cam.distance + 4.5 * dt).min(20.0);
        }
        if down(VK_E) {
            cam.distance = (cam.distance - 4.5 * dt).max(3.5);
        }

        // Right-mouse drag + wheel zoom
        let rmb = INTERACTIVE_RMB_DOWN.load(Ordering::SeqCst);
        let mx = INTERACTIVE_MOUSE_X.load(Ordering::Relaxed);
        let my = INTERACTIVE_MOUSE_Y.load(Ordering::Relaxed);
        if rmb && last_prev_rmb {
            cam.yaw += ((mx - last_mx) as f32) * 0.0055;
            cam.pitch = (cam.pitch - ((my - last_my) as f32) * 0.0045).clamp(0.08, 1.35);
        }
        last_prev_rmb = rmb;
        last_mx = mx;
        last_my = my;
        let wheel = INTERACTIVE_WHEEL_DELTA.swap(0, Ordering::SeqCst);
        if wheel != 0 {
            let hx = (mx * target_rw as i32) / cur_sw as i32;
            let hy = (my * target_rh as i32) / cur_sh as i32;
            if hud.visible
                && hud_layout.visible_rows < HudItem::COUNT
                && hud_layout.panel_rect.contains(hx, hy)
            {
                let step = -(wheel / 120);
                hud.scroll_by(
                    if step == 0 { -wheel.signum() } else { step },
                    hud_layout.visible_rows,
                );
            } else {
                cam.distance = (cam.distance - (wheel as f32 / 120.0) * 0.75).clamp(3.5, 20.0);
            }
        }

        // XInput slot 0: thumbsticks/triggers for camera, D-Pad/A/B for HUD
        if let Some((_, xget)) = xinput {
            let mut xs = XINPUT_STATE::default();
            if unsafe { xget(0, &mut xs) } == 0 {
                let btns = xs.Gamepad.wButtons;
                let pressed = btns & !prev_pad_buttons;
                prev_pad_buttons = btns;
                if (pressed & (XINPUT_GAMEPAD_B | XINPUT_GAMEPAD_BACK)) != 0 {
                    hud.visible = !hud.visible;
                    hud.dirty = true;
                }
                if hud.visible {
                    if (pressed & XINPUT_GAMEPAD_DPAD_UP) != 0 {
                        hud.move_selection(-1);
                        hud.ensure_selected_visible(hud_layout.visible_rows);
                    }
                    if (pressed & XINPUT_GAMEPAD_DPAD_DOWN) != 0 {
                        hud.move_selection(1);
                        hud.ensure_selected_visible(hud_layout.visible_rows);
                    }
                    if (pressed & XINPUT_GAMEPAD_DPAD_LEFT) != 0 {
                        let act =
                            settings.apply_hud_step(HudItem::from_index(hud.selected_idx), -1);
                        hud.dirty = true;
                        if act != HudAction::None {
                            action_queue.push(act);
                        }
                    }
                    if (pressed & (XINPUT_GAMEPAD_DPAD_RIGHT | XINPUT_GAMEPAD_A)) != 0 {
                        let act = settings.apply_hud_step(HudItem::from_index(hud.selected_idx), 1);
                        hud.dirty = true;
                        if act != HudAction::None {
                            action_queue.push(act);
                        }
                    }
                }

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

        if !telemetry.paused {
            cam.anim_time += dt;
        }

        // Apply live backend mutations (Resolution, VRAM pressure, CPU workers, Audio voices)
        if settings.resolution != applied_res {
            applied_res = settings.resolution;
            let (rw, rh) = applied_res.dimensions();
            let (fit_w, fit_h) = fitted_window_client_size(rw, rh);
            let (ow, oh) = adjust_window_outer_size(fit_w as i32, fit_h as i32);
            unsafe {
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    0,
                    0,
                    ow,
                    oh,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            INTERACTIVE_SWAP_W.store(fit_w, Ordering::SeqCst);
            INTERACTIVE_SWAP_H.store(fit_h, Ordering::SeqCst);
            if let Some(ref mut r) = d3d_renderer {
                let _ = r.resize_interactive(rw, rh, fit_w, fit_h);
            }
            hud.dirty = true;
        } else if let Some(ref mut r) = d3d_renderer {
            let (rw, rh) = settings.resolution.dimensions();
            if r.output_dims() != (rw, rh) || r.swapchain_dims() != (cur_sw, cur_sh) {
                let _ = r.resize_interactive(rw, rh, cur_sw, cur_sh);
                hud.dirty = true;
            }
        }

        if settings.workload_preset != applied_preset {
            let is_extreme = settings.workload_preset == WorkloadPreset::Extreme;
            worker_pool.set_heavy_stress(is_extreme);
            if is_extreme {
                if iocp_worker.is_none() {
                    iocp_worker = LiveIocpStreamWorker::start(pak_path).ok();
                }
            } else {
                iocp_worker = None;
            }
            applied_preset = settings.workload_preset;
            hud.dirty = true;
        }
        if settings.vram_pressure_mb != applied_vram {
            if let Some(ref mut r) = d3d_renderer {
                settings.vram_pressure_mb = r.set_vram_pressure_mb(settings.vram_pressure_mb);
            }
            applied_vram = settings.vram_pressure_mb;
            hud.dirty = true;
        }
        if settings.cpu_workers != applied_workers {
            worker_pool.set_worker_count(settings.cpu_workers as usize);
            applied_workers = settings.cpu_workers;
            hud.dirty = true;
        }
        if settings.audio_voices != applied_voices {
            if let Some(ref ah) = audio_handle {
                ah.set_voices(settings.audio_voices);
            }
            applied_voices = settings.audio_voices;
            hud.dirty = true;
        }
        if let Some(ref mut r) = d3d_renderer {
            let _ = r.tick_adaptive_vram(settings.vram_target, false);
        }

        // Dispatch live edge-case bursts (`R` key or HUD burst buttons)
        if INTERACTIVE_BURST_REQ.swap(false, Ordering::SeqCst) {
            action_queue.push(HudAction::FireVehBurst);
            action_queue.push(HudAction::FireIocpBurst);
            action_queue.push(HudAction::FireResizeBurst);
        }
        for act in action_queue {
            match act {
                HudAction::FireVehBurst => {
                    if let Ok(mut b) = burst_shared.lock() {
                        b.veh = "Running...".to_string();
                    }
                    let bs = Arc::clone(&burst_shared);
                    std::thread::spawn(move || {
                        let res = veh::run_suite(false);
                        if let Ok(mut b) = bs.lock() {
                            b.veh = format!(
                                "{} {}/{} ({:.1}ms)",
                                if res.passed { "PASS" } else { "FAIL" },
                                res.checks.iter().filter(|c| c.passed).count(),
                                res.checks.len(),
                                res.duration_ms
                            );
                        }
                    });
                    hud.dirty = true;
                }
                HudAction::FireIocpBurst => {
                    if let Ok(mut b) = burst_shared.lock() {
                        b.iocp = "Running...".to_string();
                    }
                    let bs = Arc::clone(&burst_shared);
                    let pak_clone = pak_path.to_path_buf();
                    std::thread::spawn(move || {
                        let (res, _) = vfs::run_suite(&pak_clone, false);
                        if let Ok(mut b) = bs.lock() {
                            b.iocp = format!(
                                "{} {}/{} ({:.1}ms)",
                                if res.passed { "PASS" } else { "FAIL" },
                                res.checks.iter().filter(|c| c.passed).count(),
                                res.checks.len(),
                                res.duration_ms
                            );
                        }
                    });
                    hud.dirty = true;
                }
                HudAction::FireResizeBurst => {
                    let rt0 = clock.now_ticks();
                    let fc0 = build_frame_constants(0, 0, &CameraParams::default(), Mat4::IDENTITY);
                    let finite = fc0.view_proj.iter().all(|v| v.is_finite());
                    let mut resize_ok = finite;
                    if let Some(ref mut r) = d3d_renderer {
                        let (rw, rh) = settings.resolution.dimensions();
                        let (sw, sh) = r.swapchain_dims();
                        resize_ok &= r.resize_interactive(64, 64, sw, sh).is_ok()
                            && r.resize_interactive(rw, rh, sw, sh).is_ok();
                    }
                    let ms = clock.elapsed_ms(rt0, clock.now_ticks());
                    if let Ok(mut b) = burst_shared.lock() {
                        b.resize = if resize_ok {
                            format!("PASS 0x0 ({ms:.1}ms)")
                        } else {
                            "FAIL".to_string()
                        };
                    }
                    hud.dirty = true;
                }
                _ => {}
            }
        }

        if let Ok(b) = burst_shared.lock() {
            telemetry.bursts = b.clone();
        }
        std::hint::black_box(worker_pool.total_work_ticks());

        // Update telemetry snapshot & regenerate HUD texture cleanly when dirty or on 100ms cadence
        hud_refresh_ms += dt_ms;
        if hud.dirty || hud_refresh_ms >= 100.0 || hud_rgba.is_empty() {
            let slice: Vec<f64> = frame_window.iter().copied().collect();
            let (avg, l1, l01) = compute_fps_percentiles(&slice);
            telemetry.fps = avg;
            telemetry.one_pct_low_fps = l1;
            telemetry.point_one_pct_low_fps = l01;
            if let Some(ref r) = d3d_renderer {
                let g = r.last_gpu_ms();
                telemetry.gpu_ms = if g > 0.0 { g } else { dt_ms };
                let (vu, vb) = r.query_vram_mb();
                telemetry.vram_used_mb = vu;
                telemetry.vram_budget_mb = vb;
                telemetry.triangles_per_frame = r.last_triangles_per_frame();
                telemetry.draw_calls = r.last_draw_calls();
                telemetry.indirect_batches = r.last_indirect_batches();
                let vstats = r.adaptive_vram_stats(settings.vram_target);
                telemetry.streamed_chunks_resident = vstats.resident_chunks;
                telemetry.streamed_chunks_evicted = vstats.evicted_chunks;
                telemetry.streamed_vram_mb = vstats.streamed_mb;
            }
            telemetry.cpu_active_workers = worker_pool.active_count() as u32;
            telemetry.cpu_total_cores = settings.host_logical_cores.max(1);
            telemetry.iocp_mb_per_sec = iocp_worker.as_ref().map_or(0.0, |w| w.mb_per_sec());
            let (hud_w, hud_h) = settings.resolution.dimensions();
            let (bytes, layout) =
                render_hud_overlay_rgba(hud_w, hud_h, &hud, &settings, &telemetry);
            hud_rgba = bytes;
            hud_layout = layout;
            hud.dirty = false;
            hud_refresh_ms = 0.0;
        }

        // Render frame (D3D12 hardware or GDI software fallback)
        if let Some(ref mut r) = d3d_renderer {
            if r.render_interactive_frame(&cam, &settings, Some(&hud_rgba), 0)
                .is_err()
            {
                unsafe { Sleep(16) };
            } else {
                let g_ms = r.last_gpu_ms();
                settings.update_auto_drs(if g_ms > 0.0 { g_ms } else { dt_ms });
            }
        } else if let Some((ref mesh, ref ca, ref cn, ref ba, ref bn)) = fallback_assets {
            let rw = cur_sw.clamp(160, 640);
            let rh = cur_sh.clamp(90, 360);
            let textures = SceneTextures {
                courtyard_albedo: ca,
                courtyard_normal: cn,
                bronze_albedo: ba,
                bronze_normal: bn,
            };
            let mut rgba = render_reference_scene(rw, rh, mesh, &textures, &cam);
            let _ = composite_hud_over_rgba(rw, rh, &mut rgba, &hud, &settings, &telemetry);
            present_gdi_fallback(hwnd, cur_sw, cur_sh, rw, rh, &rgba);
        }

        // Closed-loop FPS Cap pacer (`30`, `60`, `120` FPS)
        let cap = settings.fps_cap.target_fps();
        if cap > 0 {
            let target_ticks = (clock.freq() as f64) / (cap as f64);
            next_cap_deadline += target_ticks;
            let now2 = clock.now_ticks() as f64;
            if now2 - next_cap_deadline > target_ticks * 2.0 {
                next_cap_deadline = now2 + target_ticks;
            }
            loop {
                let n = clock.now_ticks();
                let rem_ms = ((next_cap_deadline - n as f64) * 1000.0) / (clock.freq() as f64);
                if rem_ms <= 0.0 {
                    break;
                }
                if rem_ms > 1.8 && !pacer_timer.is_null() {
                    let due_100ns = -((rem_ms - 1.0).max(0.5) * 10_000.0) as i64;
                    unsafe {
                        SetWaitableTimer(
                            pacer_timer,
                            &due_100ns,
                            0,
                            ptr::null(),
                            ptr::null_mut(),
                            0,
                        );
                        WaitForSingleObject(pacer_timer, 20);
                    }
                } else {
                    std::hint::spin_loop();
                }
            }
        } else {
            next_cap_deadline = clock.now_ticks() as f64;
        }

        // Update concise window title bar
        title_timer_ms += dt_ms;
        if title_timer_ms >= 250.0 {
            let (rw, rh) = settings.resolution.dimensions();
            let title_text = format!(
                "LayerBench v0.4.0 [{} | {}] | {:.1} FPS | {}x{} ({}%) | Tris: {:.2}M | RT: {} | VRAM: {:.0}/{:.0} MiB | Tab/F1:HUD | 1-4:Res | Esc:Quit",
                telemetry.backend_tag,
                settings.workload_preset.label(),
                telemetry.fps,
                rw,
                rh,
                settings.effective_scale_pct(),
                telemetry.triangles_per_frame as f64 / 1_000_000.0,
                if settings.rt_supported {
                    settings.rt_mode.label()
                } else {
                    "N/A"
                },
                telemetry.vram_used_mb,
                telemetry.vram_budget_mb
            );
            let w_title = to_wide(&title_text);
            unsafe {
                SetWindowTextW(hwnd, w_title.as_ptr());
            }
            title_timer_ms = 0.0;
        }
    }

    if !pacer_timer.is_null() {
        unsafe { CloseHandle(pacer_timer) };
    }
    drop(iocp_worker);
    drop(audio_handle);
    drop(worker_pool);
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
