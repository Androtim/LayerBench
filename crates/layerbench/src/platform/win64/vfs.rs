//! Suite 04: Wildcard FindFirstFileW, GetFileAttributesExW, 64-way IOCP overlapped streaming,
//! CancelIoEx cancellation, unaligned/odd & 0/EOF reads, case-insensitive path, Unicode temp round-trip,
//! path-traversal rejection, and SHA-256 PAK integrity.

use super::ffi::{
    CREATE_ALWAYS, CloseHandle, CreateDirectoryW, CreateEventW, CreateFileW,
    CreateIoCompletionPort, CreateNamedPipeW, DeleteFileW, ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF,
    ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PATH_NOT_FOUND, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FindClose, FindFirstFileW,
    FindNextFileW, GENERIC_READ, GENERIC_WRITE, GetCurrentProcessId, GetFileAttributesExW,
    GetFileSizeEx, GetLastError, GetOverlappedResult, GetQueuedCompletionStatus, HANDLE, INFINITE,
    INVALID_HANDLE_VALUE, OPEN_EXISTING, OVERLAPPED, PIPE_ACCESS_INBOUND, QpcClock, ReadFile,
    RemoveDirectoryW, WIN32_FILE_ATTRIBUTE_DATA, WIN32_FIND_DATAW, WriteFile, from_wide_z,
    resolve_cancel_io_ex, to_wide,
};
use crate::json::JsonValue;
use crate::pak::{AssetPack, ensure_and_verify_pak, validate_virtual_path};
use crate::platform::{CheckRecorder, SuiteResult};
use crate::sha256::to_hex;
use std::ffi::c_void;
use std::path::Path;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

pub fn run_suite(pak_path: &Path, torture: bool) -> (SuiteResult, Option<AssetPack>) {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    if let Err(e) = ensure_and_verify_pak(pak_path) {
        let mut rec = CheckRecorder::with_capacity(1);
        rec.record("pak_bootstrap", "Ensure PAK Exists", || Err(e.clone()));
        let mut d = JsonValue::object();
        d.push_field("error", JsonValue::from(e.clone()));
        return (
            SuiteResult {
                id: "04_vfs_async_streaming",
                name: "VFS Async Streaming & Integrity",
                passed: false,
                duration_ms: clock.elapsed_ms(t0, clock.now_ticks()),
                summary: e,
                checks: rec.checks,
                details: d,
            },
            None,
        );
    }

    let mut rec = CheckRecorder::with_capacity(10);
    let parent_dir = pak_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let target_name = pak_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("layerbench_scene.pak");

    // 1. FindFirstFileW / FindNextFileW wildcard enumeration (*.pak + *.nope)
    let mut found_file_size = 0u64;
    let mut enum_count = 0u32;
    rec.record(
        "find_first_wildcard_enum",
        "FindFirstFileW/NextFileW (*.pak + *.nope)",
        || {
            let pak_pat = to_wide(&format!("{}\\*.pak", parent_dir.display()));
            let mut fd = WIN32_FIND_DATAW::default();
            let h = unsafe { FindFirstFileW(pak_pat.as_ptr(), &mut fd) };
            if h == INVALID_HANDLE_VALUE {
                return Err(format!("FindFirstFileW(*.pak) failed ({})", unsafe {
                    GetLastError()
                }));
            }
            let mut found_pak = false;
            loop {
                let fname = from_wide_z(&fd.cFileName);
                enum_count += 1;
                if fname.eq_ignore_ascii_case(target_name) {
                    found_pak = true;
                    found_file_size = ((fd.nFileSizeHigh as u64) << 32) | (fd.nFileSizeLow as u64);
                }
                if unsafe { FindNextFileW(h, &mut fd) } == 0 {
                    break;
                }
            }
            unsafe { FindClose(h) };

            let nope_pat = to_wide(&format!("{}\\*.nope", parent_dir.display()));
            let h_nope = unsafe { FindFirstFileW(nope_pat.as_ptr(), &mut fd) };
            let nope_err = unsafe { GetLastError() };
            if h_nope != INVALID_HANDLE_VALUE {
                unsafe { FindClose(h_nope) };
                return Err("FindFirstFileW(*.nope) unexpectedly matched".to_string());
            }
            if !found_pak || found_file_size == 0 || nope_err != ERROR_FILE_NOT_FOUND {
                return Err(format!(
                    "Wildcard check failed: found={found_pak}, size={found_file_size}, nope_err={nope_err}"
                ));
            }
            Ok(format!(
                "*.pak found {target_name} ({found_file_size} B), *.nope=ERROR_FILE_NOT_FOUND"
            ))
        },
    );

    // 2. GetFileAttributesExW size & timestamp consistency
    let wide_pak = to_wide(&pak_path.to_string_lossy());
    rec.record(
        "file_attributes_consistency",
        "GetFileAttributesExW Size & Timestamp",
        || {
            let mut fad = WIN32_FILE_ATTRIBUTE_DATA::default();
            if unsafe { GetFileAttributesExW(wide_pak.as_ptr(), 0, &mut fad as *mut _ as *mut c_void) }
                == 0
            {
                return Err(format!("GetFileAttributesExW failed ({})", unsafe {
                    GetLastError()
                }));
            }
            let attr_size = ((fad.nFileSizeHigh as u64) << 32) | (fad.nFileSizeLow as u64);
            let h = HandleGuard(unsafe {
                CreateFileW(
                    wide_pak.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    ptr::null_mut(),
                )
            });
            if h.0 == INVALID_HANDLE_VALUE {
                return Err("CreateFileW for GetFileSizeEx failed".to_string());
            }
            let mut size_ex = 0i64;
            if unsafe { GetFileSizeEx(h.0, &mut size_ex) } == 0 {
                return Err("GetFileSizeEx failed".to_string());
            }
            let write_ts =
                ((fad.ftLastWriteTime.dwHighDateTime as u64) << 32) | (fad.ftLastWriteTime.dwLowDateTime as u64);
            let is_dir = (fad.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
            if is_dir
                || attr_size != found_file_size
                || size_ex as u64 != attr_size
                || write_ts == 0
            {
                return Err(format!(
                    "Attribute mismatch: dir={is_dir}, attr_sz={attr_size}, size_ex={size_ex}, find_sz={found_file_size}"
                ));
            }
            Ok(format!("size={attr_size} B matches across 3 APIs, mtime_ft=0x{write_ts:x}"))
        },
    );

    // 3. CreateIoCompletionPort 64 concurrent in-flight overlapped reads
    let mut streamed_bytes = Vec::new();
    let mut async_chunks = 0u32;
    rec.record(
        "iocp_64_in_flight_reads",
        "CreateIoCompletionPort 64 In-Flight Overlapped Reads",
        || {
            let file_h = HandleGuard(unsafe {
                CreateFileW(
                    wide_pak.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    ptr::null_mut(),
                )
            });
            if file_h.0 == INVALID_HANDLE_VALUE {
                return Err(format!("CreateFileW(OVERLAPPED) failed ({})", unsafe {
                    GetLastError()
                }));
            }
            let iocp = HandleGuard(unsafe {
                CreateIoCompletionPort(file_h.0, ptr::null_mut(), 0x4C42_494F, 4)
            });
            if iocp.0.is_null() {
                return Err("CreateIoCompletionPort failed".to_string());
            }

            let total_size = found_file_size as usize;
            let in_flight: usize = 64;
            let chunk: usize = if torture {
                2048
            } else {
                (total_size / in_flight).clamp(1024, 4096)
            };
            streamed_bytes.resize(total_size, 0u8);

            struct Slot {
                ov: OVERLAPPED,
                offset: usize,
                len: usize,
                buf: Vec<u8>,
                active: bool,
            }
            let mut slots: Vec<Slot> = (0..in_flight)
                .map(|_| Slot {
                    ov: OVERLAPPED::default(),
                    offset: 0,
                    len: 0,
                    buf: vec![0u8; chunk],
                    active: false,
                })
                .collect();

            let mut next_offset = 0usize;
            let mut in_flight_cnt = 0usize;
            let mut max_in_flight = 0usize;

            for slot in &mut slots {
                if next_offset >= total_size {
                    break;
                }
                let to_read = (total_size - next_offset).min(chunk);
                slot.ov = OVERLAPPED::default();
                slot.ov.Offset = (next_offset as u64 & 0xFFFF_FFFF) as u32;
                slot.ov.OffsetHigh = ((next_offset as u64) >> 32) as u32;
                slot.offset = next_offset;
                slot.len = to_read;
                slot.active = true;
                let mut imm = 0u32;
                let ok = unsafe {
                    ReadFile(
                        file_h.0,
                        slot.buf.as_mut_ptr() as *mut c_void,
                        to_read as u32,
                        &mut imm,
                        &mut slot.ov,
                    )
                };
                if ok == 0 {
                    let err = unsafe { GetLastError() };
                    if err != ERROR_IO_PENDING {
                        return Err(format!("Overlapped ReadFile failed ({err})"));
                    }
                }
                next_offset += to_read;
                in_flight_cnt += 1;
                max_in_flight = max_in_flight.max(in_flight_cnt);
            }

            while in_flight_cnt > 0 {
                let mut xfer = 0u32;
                let mut key = 0usize;
                let mut ov_ptr: *mut OVERLAPPED = ptr::null_mut();
                let ok = unsafe {
                    GetQueuedCompletionStatus(iocp.0, &mut xfer, &mut key, &mut ov_ptr, INFINITE)
                };
                if ok == 0 || ov_ptr.is_null() {
                    return Err(format!("GetQueuedCompletionStatus failed ({})", unsafe {
                        GetLastError()
                    }));
                }
                in_flight_cnt -= 1;
                async_chunks += 1;

                let slot_idx = slots
                    .iter()
                    .position(|s| s.active && std::ptr::eq(&raw const s.ov, ov_ptr))
                    .ok_or_else(|| "Unmatched IOCP OVERLAPPED pointer".to_string())?;
                let copy_len = (xfer as usize).min(slots[slot_idx].len);
                let off = slots[slot_idx].offset;
                streamed_bytes[off..off + copy_len]
                    .copy_from_slice(&slots[slot_idx].buf[..copy_len]);
                slots[slot_idx].active = false;

                if next_offset < total_size {
                    let to_read = (total_size - next_offset).min(chunk);
                    let slot = &mut slots[slot_idx];
                    slot.ov = OVERLAPPED::default();
                    slot.ov.Offset = (next_offset as u64 & 0xFFFF_FFFF) as u32;
                    slot.ov.OffsetHigh = ((next_offset as u64) >> 32) as u32;
                    slot.offset = next_offset;
                    slot.len = to_read;
                    slot.active = true;
                    let mut imm = 0u32;
                    let r_ok = unsafe {
                        ReadFile(
                            file_h.0,
                            slot.buf.as_mut_ptr() as *mut c_void,
                            to_read as u32,
                            &mut imm,
                            &mut slot.ov,
                        )
                    };
                    if r_ok == 0 {
                        let err = unsafe { GetLastError() };
                        if err != ERROR_IO_PENDING {
                            return Err(format!("Overlapped ReadFile next failed ({err})"));
                        }
                    }
                    next_offset += to_read;
                    in_flight_cnt += 1;
                }
            }
            if max_in_flight < 64 {
                return Err(format!("Expected 64 in-flight slots, got {max_in_flight}"));
            }
            Ok(format!(
                "{max_in_flight} concurrent in-flight slots, {async_chunks} IOCP chunks ({total_size} B)"
            ))
        },
    );

    // 4. CancelIoEx mid-flight read cancellation safety
    rec.record(
        "cancel_io_ex_safety",
        "CancelIoEx Mid-Flight Cancellation Safety",
        || {
            let cancel_fn = resolve_cancel_io_ex()
                .ok_or_else(|| "CancelIoEx unavailable in kernel32".to_string())?;
            let pipe_name = to_wide(&format!("\\\\.\\pipe\\LayerBenchCancelProbe_{}", unsafe {
                GetCurrentProcessId()
            }));
            let srv = HandleGuard(unsafe {
                CreateNamedPipeW(
                    pipe_name.as_ptr(),
                    PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED,
                    0,
                    1,
                    4096,
                    4096,
                    1000,
                    ptr::null_mut(),
                )
            });
            if srv.0 == INVALID_HANDLE_VALUE {
                return Err(format!("CreateNamedPipeW failed ({})", unsafe {
                    GetLastError()
                }));
            }
            let cli = HandleGuard(unsafe {
                CreateFileW(
                    pipe_name.as_ptr(),
                    GENERIC_WRITE,
                    0,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    ptr::null_mut(),
                )
            });
            if cli.0 == INVALID_HANDLE_VALUE {
                return Err(format!("Pipe client open failed ({})", unsafe {
                    GetLastError()
                }));
            }
            let ev = HandleGuard(unsafe { CreateEventW(ptr::null_mut(), 1, 0, ptr::null()) });
            if ev.0.is_null() {
                return Err("CreateEventW for CancelIoEx failed".to_string());
            }
            let mut ov = OVERLAPPED {
                hEvent: ev.0,
                ..OVERLAPPED::default()
            };
            let mut buf = [0u8; 64];
            let mut imm = 0u32;
            let r_ok = unsafe {
                ReadFile(
                    srv.0,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut imm,
                    &mut ov,
                )
            };
            let r_err = unsafe { GetLastError() };
            if r_ok != 0 || r_err != ERROR_IO_PENDING {
                return Err(format!(
                    "Expected ERROR_IO_PENDING on empty pipe: ok={r_ok}, err={r_err}"
                ));
            }
            let c_ok = unsafe { cancel_fn(srv.0, &mut ov) };
            let mut xfer = 0u32;
            let g_ok = unsafe { GetOverlappedResult(srv.0, &mut ov, &mut xfer, 1) };
            let g_err = unsafe { GetLastError() };
            if c_ok == 0 || g_ok != 0 || g_err != ERROR_OPERATION_ABORTED {
                return Err(format!(
                    "CancelIoEx mismatch: c_ok={c_ok}, g_ok={g_ok}, g_err={g_err}"
                ));
            }
            Ok(format!(
                "Pending ReadFile cancelled cleanly -> ERROR_OPERATION_ABORTED({g_err})"
            ))
        },
    );

    // 5. Unaligned offset & odd-length read (offset=13, len=4099)
    rec.record(
        "unaligned_odd_read",
        "Unaligned Offset (13) & Odd Length (4099) Read",
        || {
            const OFF: usize = 13;
            const LEN: usize = 4099;
            if streamed_bytes.len() < OFF + LEN {
                return Err("Streamed PAK too small for unaligned probe".to_string());
            }
            let fh = HandleGuard(unsafe {
                CreateFileW(
                    wide_pak.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    ptr::null_mut(),
                )
            });
            let ev = HandleGuard(unsafe { CreateEventW(ptr::null_mut(), 1, 0, ptr::null()) });
            if fh.0 == INVALID_HANDLE_VALUE || ev.0.is_null() {
                return Err("Failed opening overlapped handle for unaligned read".to_string());
            }
            let mut ov = OVERLAPPED {
                Offset: OFF as u32,
                hEvent: ev.0,
                ..OVERLAPPED::default()
            };
            let mut buf = vec![0u8; LEN];
            let mut xfer = 0u32;
            let ok = unsafe {
                ReadFile(
                    fh.0,
                    buf.as_mut_ptr() as *mut c_void,
                    LEN as u32,
                    &mut xfer,
                    &mut ov,
                )
            };
            if ok == 0 {
                let err = unsafe { GetLastError() };
                if err != ERROR_IO_PENDING {
                    return Err(format!("Unaligned ReadFile failed ({err})"));
                }
            }
            if unsafe { GetOverlappedResult(fh.0, &mut ov, &mut xfer, 1) } == 0
                || xfer as usize != LEN
                || buf != streamed_bytes[OFF..OFF + LEN]
            {
                return Err(format!("Unaligned read mismatch: xfer={xfer}/{LEN}"));
            }
            Ok(format!("offset={OFF}, len={LEN} verified byte-for-byte"))
        },
    );

    // 6. 0-byte & past-EOF boundary reads
    rec.record(
        "zero_and_past_eof_reads",
        "0-Byte, Straddling-EOF & Past-EOF Reads",
        || {
            let fh = HandleGuard(unsafe {
                CreateFileW(
                    wide_pak.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    ptr::null_mut(),
                )
            });
            if fh.0 == INVALID_HANDLE_VALUE {
                return Err("CreateFileW failed for boundary reads".to_string());
            }
            let mut dummy = [0u8; 256];
            let mut xfer = 999u32;
            let mut ov0 = OVERLAPPED {
                Offset: 64,
                ..OVERLAPPED::default()
            };
            let z_ok = unsafe {
                ReadFile(
                    fh.0,
                    dummy.as_mut_ptr() as *mut c_void,
                    0,
                    &mut xfer,
                    &mut ov0,
                )
            };
            if z_ok == 0 || xfer != 0 {
                return Err(format!("0-byte read failed: ok={z_ok}, xfer={xfer}"));
            }

            // Past-EOF read
            let past_off = found_file_size + 4096;
            let mut ov_past = OVERLAPPED {
                Offset: (past_off & 0xFFFF_FFFF) as u32,
                OffsetHigh: (past_off >> 32) as u32,
                ..OVERLAPPED::default()
            };
            let mut xfer_past = 999u32;
            let p_ok = unsafe {
                ReadFile(
                    fh.0,
                    dummy.as_mut_ptr() as *mut c_void,
                    256,
                    &mut xfer_past,
                    &mut ov_past,
                )
            };
            let p_err = unsafe { GetLastError() };
            if p_ok != 0 || p_err != ERROR_HANDLE_EOF || xfer_past != 0 {
                return Err(format!(
                    "Past-EOF check failed: ok={p_ok}, err={p_err}, xfer={xfer_past}"
                ));
            }

            // Straddling EOF (last 17 bytes)
            let tail_off = found_file_size - 17;
            let mut ov_tail = OVERLAPPED {
                Offset: (tail_off & 0xFFFF_FFFF) as u32,
                OffsetHigh: (tail_off >> 32) as u32,
                ..OVERLAPPED::default()
            };
            let mut xfer_tail = 0u32;
            let t_ok = unsafe {
                ReadFile(
                    fh.0,
                    dummy.as_mut_ptr() as *mut c_void,
                    256,
                    &mut xfer_tail,
                    &mut ov_tail,
                )
            };
            if t_ok == 0 || xfer_tail != 17 || dummy[..17] != streamed_bytes[tail_off as usize..] {
                return Err(format!(
                    "Tail straddle mismatch: ok={t_ok}, xfer={xfer_tail}"
                ));
            }
            Ok(format!(
                "0B=0, past-EOF=ERROR_HANDLE_EOF({p_err}), tail=17/17 B"
            ))
        },
    );

    // 7. Case-insensitive Windows path equivalence
    rec.record(
        "case_insensitive_path_equiv",
        "Case-Insensitive Path & Slash Equivalence",
        || {
            let raw_str = pak_path.to_string_lossy();
            let upper_bs = to_wide(&raw_str.replace('/', "\\").to_ascii_uppercase());
            let lower_fs = to_wide(&raw_str.replace('\\', "/").to_ascii_lowercase());
            let read64 = |w: &[u16]| -> Result<[u8; 64], String> {
                let h = HandleGuard(unsafe {
                    CreateFileW(
                        w.as_ptr(),
                        GENERIC_READ,
                        FILE_SHARE_READ,
                        ptr::null_mut(),
                        OPEN_EXISTING,
                        0,
                        ptr::null_mut(),
                    )
                });
                if h.0 == INVALID_HANDLE_VALUE {
                    return Err(format!("CreateFileW case path failed ({})", unsafe {
                        GetLastError()
                    }));
                }
                let mut buf = [0u8; 64];
                let mut got = 0u32;
                if unsafe {
                    ReadFile(
                        h.0,
                        buf.as_mut_ptr() as *mut c_void,
                        64,
                        &mut got,
                        ptr::null_mut(),
                    )
                } == 0
                    || got != 64
                {
                    return Err("Case path ReadFile failed".to_string());
                }
                Ok(buf)
            };
            let a = read64(&upper_bs)?;
            let b = read64(&lower_fs)?;
            if a != b {
                return Err("Upper/backslash vs lower/slash bytes differed".to_string());
            }
            Ok("UPPER\\BACKSLASH == lower/forward (64 B match)".to_string())
        },
    );

    // 8. Unicode filename round-trip in temp dir
    rec.record(
        "unicode_temp_filename_roundtrip",
        "UTF-16 Unicode Filename Round-Trip",
        || {
            let pid = unsafe { GetCurrentProcessId() };
            let dir_path = std::env::temp_dir().join(format!("layerbench_u16_{pid}"));
            let dir_w = to_wide(&dir_path.to_string_lossy());
            unsafe { CreateDirectoryW(dir_w.as_ptr(), ptr::null_mut()) };
            let uname = "probe_αβγ_テスト_🦀.dat";
            let file_path = dir_path.join(uname);
            let file_w = to_wide(&file_path.to_string_lossy());

            let payload = b"LAYERBENCH_UTF16_FILENAME_INTEGRITY_PAYLOAD_V2";
            {
                let h_out = HandleGuard(unsafe {
                    CreateFileW(
                        file_w.as_ptr(),
                        GENERIC_WRITE,
                        0,
                        ptr::null_mut(),
                        CREATE_ALWAYS,
                        FILE_ATTRIBUTE_NORMAL,
                        ptr::null_mut(),
                    )
                });
                if h_out.0 == INVALID_HANDLE_VALUE {
                    unsafe { RemoveDirectoryW(dir_w.as_ptr()) };
                    return Err(format!("CreateFileW(Unicode write) failed ({})", unsafe {
                        GetLastError()
                    }));
                }
                let mut written = 0u32;
                let w_ok = unsafe {
                    WriteFile(
                        h_out.0,
                        payload.as_ptr() as *const c_void,
                        payload.len() as u32,
                        &mut written,
                        ptr::null_mut(),
                    )
                };
                if w_ok == 0 || written as usize != payload.len() {
                    return Err("Unicode WriteFile failed".to_string());
                }
            }

            // Enumerate with FindFirstFileW and verify UTF-16 name
            let pat = to_wide(&format!("{}\\*", dir_path.display()));
            let mut fd = WIN32_FIND_DATAW::default();
            let fh = unsafe { FindFirstFileW(pat.as_ptr(), &mut fd) };
            let mut saw_unicode = false;
            if fh != INVALID_HANDLE_VALUE {
                loop {
                    if from_wide_z(&fd.cFileName) == uname {
                        saw_unicode = true;
                    }
                    if unsafe { FindNextFileW(fh, &mut fd) } == 0 {
                        break;
                    }
                }
                unsafe { FindClose(fh) };
            }

            let mut read_buf = vec![0u8; payload.len()];
            {
                let h_in = HandleGuard(unsafe {
                    CreateFileW(
                        file_w.as_ptr(),
                        GENERIC_READ,
                        FILE_SHARE_READ,
                        ptr::null_mut(),
                        OPEN_EXISTING,
                        0,
                        ptr::null_mut(),
                    )
                });
                let mut got = 0u32;
                if h_in.0 == INVALID_HANDLE_VALUE
                    || unsafe {
                        ReadFile(
                            h_in.0,
                            read_buf.as_mut_ptr() as *mut c_void,
                            payload.len() as u32,
                            &mut got,
                            ptr::null_mut(),
                        )
                    } == 0
                    || got as usize != payload.len()
                {
                    let _ = unsafe { DeleteFileW(file_w.as_ptr()) };
                    let _ = unsafe { RemoveDirectoryW(dir_w.as_ptr()) };
                    return Err("Unicode ReadFile failed".to_string());
                }
            }
            let _ = unsafe { DeleteFileW(file_w.as_ptr()) };
            let _ = unsafe { RemoveDirectoryW(dir_w.as_ptr()) };

            if !saw_unicode || read_buf != payload {
                return Err(format!("Unicode roundtrip mismatch (saw={saw_unicode})"));
            }
            Ok(format!(
                "UTF-16 '{uname}' written, FindFirst matched, verified & deleted"
            ))
        },
    );

    // 9. Path-traversal escape rejection
    let mut traversal_rejected = 0usize;
    rec.record(
        "path_traversal_rejection",
        "Path Traversal, Drive & NUL Rejection",
        || {
            let probes = [
                "../secret.txt",
                "textures/../../Windows/win.ini",
                "C:\\Windows\\System32\\drivers\\etc\\hosts",
                "/etc/passwd",
                "meshes\\bad.bin",
                "meshes/null\0byte.bin",
            ];
            for p in probes {
                if validate_virtual_path(p).is_err() {
                    traversal_rejected += 1;
                }
            }
            let bad_win = to_wide(&format!(
                "{}\\__layerbench_nonexistent_dir__\\..\\probe.pak",
                parent_dir.display()
            ));
            let bad_h = unsafe {
                CreateFileW(
                    bad_win.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    ptr::null_mut(),
                )
            };
            let win_err = unsafe { GetLastError() };
            let win_ok = bad_h == INVALID_HANDLE_VALUE
                && (win_err == ERROR_FILE_NOT_FOUND || win_err == ERROR_PATH_NOT_FOUND);
            if bad_h != INVALID_HANDLE_VALUE {
                unsafe { CloseHandle(bad_h) };
            }
            if traversal_rejected != probes.len() || !win_ok {
                return Err(format!(
                    "Traversal failed: {traversal_rejected}/{}, win_ok={win_ok}",
                    probes.len()
                ));
            }
            Ok(format!(
                "{traversal_rejected}/{} probes + Win32 escape rejected",
                probes.len()
            ))
        },
    );

    // 10. Full AssetPack SHA-256 verification from streamed bytes
    let mut pak_opt = None;
    let mut pak_sha_hex = String::new();
    let mut pak_entries = 0usize;
    rec.record(
        "pak_sha256_integrity",
        "Streamed PAK Manifest & Entry SHA-256",
        || {
            let pak = AssetPack::parse_and_verify(std::mem::take(&mut streamed_bytes))?;
            pak_sha_hex = to_hex(&pak.whole_sha256);
            pak_entries = pak.entries.len();
            pak_opt = Some(pak);
            Ok(format!(
                "{pak_entries} entries verified (sha256={})",
                &pak_sha_hex[..16]
            ))
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();

    let mut details = JsonValue::object();
    details.push_field("find_first_entries_seen", JsonValue::from(enum_count));
    details.push_field("pak_size_bytes", JsonValue::from(found_file_size));
    details.push_field("iocp_overlapped_chunks", JsonValue::from(async_chunks));
    details.push_field("pak_entries_verified", JsonValue::from(pak_entries));
    details.push_field("pak_sha256", JsonValue::from(pak_sha_hex));
    details.push_field(
        "traversal_probes_rejected",
        JsonValue::from(traversal_rejected),
    );

    let summary = if passed {
        format!(
            "{} KiB (64-way IOCP/{async_chunks} chunks), {}/{} checks OK",
            found_file_size / 1024,
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    (
        SuiteResult {
            id: "04_vfs_async_streaming",
            name: "VFS Async Streaming & Integrity",
            passed,
            duration_ms: elapsed_ms,
            summary,
            checks: rec.checks,
            details,
        },
        pak_opt,
    )
}

/// Continuous 64-op overlapped IOCP async I/O streaming worker used in `Extreme` workload mode.
pub struct LiveIocpStreamWorker {
    stop: Arc<AtomicBool>,
    bytes_streamed: Arc<AtomicU64>,
    ops_completed: Arc<AtomicU64>,
    errors: Arc<AtomicU64>,
    started_at: Instant,
    thread: Option<JoinHandle<()>>,
}

impl LiveIocpStreamWorker {
    pub fn start(pak_path: &Path) -> Result<Self, String> {
        ensure_and_verify_pak(pak_path)?;
        let wide_pak = to_wide(&pak_path.to_string_lossy());
        let stop = Arc::new(AtomicBool::new(false));
        let bytes_streamed = Arc::new(AtomicU64::new(0));
        let ops_completed = Arc::new(AtomicU64::new(0));
        let errors = Arc::new(AtomicU64::new(0));

        let stop_t = Arc::clone(&stop);
        let bytes_t = Arc::clone(&bytes_streamed);
        let ops_t = Arc::clone(&ops_completed);
        let err_t = Arc::clone(&errors);

        let handle = thread::spawn(move || {
            let file_h = HandleGuard(unsafe {
                CreateFileW(
                    wide_pak.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    ptr::null_mut(),
                )
            });
            if file_h.0 == INVALID_HANDLE_VALUE {
                err_t.fetch_add(1, Ordering::Relaxed);
                return;
            }
            let mut file_size_i64 = 0i64;
            if unsafe { GetFileSizeEx(file_h.0, &mut file_size_i64) } == 0 || file_size_i64 <= 0 {
                err_t.fetch_add(1, Ordering::Relaxed);
                return;
            }
            let total_size = file_size_i64 as usize;
            let iocp = HandleGuard(unsafe {
                CreateIoCompletionPort(file_h.0, ptr::null_mut(), 0x4C42_4558, 4)
            });
            if iocp.0.is_null() {
                err_t.fetch_add(1, Ordering::Relaxed);
                return;
            }

            const IN_FLIGHT: usize = 64;
            let chunk: usize = (total_size / IN_FLIGHT).clamp(1024, 4096);
            struct Slot {
                ov: OVERLAPPED,
                buf: Vec<u8>,
                active: bool,
            }
            let mut slots: Vec<Slot> = (0..IN_FLIGHT)
                .map(|_| Slot {
                    ov: OVERLAPPED::default(),
                    buf: vec![0u8; chunk],
                    active: false,
                })
                .collect();

            let mut next_offset = 0usize;
            let mut in_flight = 0usize;

            let submit_slot = |slot: &mut Slot, off: &mut usize| -> bool {
                let cur_off = *off;
                let to_read = (total_size - cur_off).min(chunk);
                *off = if cur_off + to_read >= total_size {
                    0
                } else {
                    cur_off + to_read
                };
                slot.ov = OVERLAPPED::default();
                slot.ov.Offset = (cur_off as u64 & 0xFFFF_FFFF) as u32;
                slot.ov.OffsetHigh = ((cur_off as u64) >> 32) as u32;
                slot.active = true;
                let mut imm = 0u32;
                let ok = unsafe {
                    ReadFile(
                        file_h.0,
                        slot.buf.as_mut_ptr() as *mut c_void,
                        to_read as u32,
                        &mut imm,
                        &mut slot.ov,
                    )
                };
                if ok == 0 {
                    let err = unsafe { GetLastError() };
                    if err != ERROR_IO_PENDING {
                        slot.active = false;
                        return false;
                    }
                }
                true
            };

            for slot in &mut slots {
                if submit_slot(slot, &mut next_offset) {
                    in_flight += 1;
                } else {
                    err_t.fetch_add(1, Ordering::Relaxed);
                }
            }

            while in_flight > 0 {
                let mut xfer = 0u32;
                let mut key = 0usize;
                let mut ov_ptr: *mut OVERLAPPED = ptr::null_mut();
                let ok = unsafe {
                    GetQueuedCompletionStatus(iocp.0, &mut xfer, &mut key, &mut ov_ptr, 50)
                };
                if ok == 0 || ov_ptr.is_null() {
                    if stop_t.load(Ordering::Acquire) {
                        if let Some(cancel) = resolve_cancel_io_ex() {
                            unsafe { cancel(file_h.0, ptr::null_mut()) };
                        }
                        // Drain remaining slots cleanly with short timeout
                        if ov_ptr.is_null() {
                            break;
                        }
                    } else {
                        continue;
                    }
                }
                in_flight -= 1;
                bytes_t.fetch_add(xfer as u64, Ordering::Relaxed);
                ops_t.fetch_add(1, Ordering::Relaxed);

                if let Some(slot) = slots
                    .iter_mut()
                    .find(|s| s.active && std::ptr::eq(&raw const s.ov, ov_ptr))
                {
                    slot.active = false;
                    if !stop_t.load(Ordering::Acquire) {
                        if submit_slot(slot, &mut next_offset) {
                            in_flight += 1;
                        } else {
                            err_t.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                if !stop_t.load(Ordering::Acquire)
                    && ops_t.load(Ordering::Relaxed).is_multiple_of(256)
                {
                    thread::yield_now();
                }
            }
        });

        Ok(Self {
            stop,
            bytes_streamed,
            ops_completed,
            errors,
            started_at: Instant::now(),
            thread: Some(handle),
        })
    }

    pub fn ops_completed(&self) -> u64 {
        self.ops_completed.load(Ordering::Relaxed)
    }

    pub fn bytes_streamed(&self) -> u64 {
        self.bytes_streamed.load(Ordering::Relaxed)
    }

    pub fn errors(&self) -> u64 {
        self.errors.load(Ordering::Relaxed)
    }

    pub fn mb_per_sec(&self) -> f64 {
        let secs = self.started_at.elapsed().as_secs_f64().max(0.001);
        (self.bytes_streamed() as f64 / (1024.0 * 1024.0)) / secs
    }
}

impl Drop for LiveIocpStreamWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}
