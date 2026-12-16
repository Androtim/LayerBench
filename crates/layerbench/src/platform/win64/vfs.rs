//! Suite 04: FindFirstFileW discovery, IOCP + overlapped async ReadFile streaming of `layerbench_scene.pak`,
//! full SHA-256 verification, and negative path-traversal checks.

use super::ffi::{
    CloseHandle, CreateFileW, CreateIoCompletionPort, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING,
    ERROR_PATH_NOT_FOUND, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FindClose, FindFirstFileW,
    FindNextFileW, GENERIC_READ, GetLastError, GetQueuedCompletionStatus, HANDLE, INFINITE,
    INVALID_HANDLE_VALUE, OPEN_EXISTING, OVERLAPPED, QpcClock, ReadFile, WIN32_FIND_DATAW,
    from_wide_z, to_wide,
};
use crate::json::JsonValue;
use crate::pak::{AssetPack, ensure_and_verify_pak, validate_virtual_path};
use crate::platform::SuiteResult;
use crate::sha256::to_hex;
use std::path::Path;
use std::ptr;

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

pub fn run_suite(pak_path: &Path) -> (SuiteResult, Option<AssetPack>) {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let mut errors = Vec::new();

    // Ensure PAK exists cleanly first
    if let Err(e) = ensure_and_verify_pak(pak_path) {
        let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
        let mut d = JsonValue::object();
        d.push_field("error", JsonValue::from(e.clone()));
        return (
            SuiteResult {
                id: "04_vfs_async_streaming",
                name: "VFS Async Streaming & Integrity",
                passed: false,
                duration_ms: elapsed_ms,
                summary: e,
                details: d,
            },
            None,
        );
    }

    // 1. FindFirstFileW directory discovery
    let parent_dir = pak_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let target_name = pak_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("layerbench_scene.pak");
    let search_pattern = format!("{}\\*", parent_dir.display());
    let wide_pattern = to_wide(&search_pattern);
    let mut find_data = WIN32_FIND_DATAW::default();
    let mut found_file_size = 0u64;
    let mut enum_count = 0u32;
    let mut found_pak = false;

    let find_h = unsafe { FindFirstFileW(wide_pattern.as_ptr(), &mut find_data) };
    if find_h != INVALID_HANDLE_VALUE {
        loop {
            let fname = from_wide_z(&find_data.cFileName);
            enum_count += 1;
            if fname.eq_ignore_ascii_case(target_name) {
                found_pak = true;
                found_file_size =
                    ((find_data.nFileSizeHigh as u64) << 32) | (find_data.nFileSizeLow as u64);
            }
            if unsafe { FindNextFileW(find_h, &mut find_data) } == 0 {
                break;
            }
        }
        unsafe { FindClose(find_h) };
    } else {
        errors.push(format!("FindFirstFileW failed ({})", unsafe {
            GetLastError()
        }));
    }
    if !found_pak || found_file_size == 0 {
        errors.push("FindFirstFileW did not locate layerbench_scene.pak".to_string());
    }

    // 2. Overlapped async ReadFile + CreateIoCompletionPort chunked streaming
    let wide_pak = to_wide(&pak_path.to_string_lossy());
    let file_h = unsafe {
        CreateFileW(
            wide_pak.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            ptr::null_mut(),
        )
    };
    let _file_guard = HandleGuard(file_h);
    let mut streamed_bytes = Vec::new();
    let mut async_chunks = 0u32;

    if file_h == INVALID_HANDLE_VALUE {
        errors.push(format!("CreateFileW(OVERLAPPED) failed ({})", unsafe {
            GetLastError()
        }));
    } else {
        let iocp = unsafe { CreateIoCompletionPort(file_h, ptr::null_mut(), 0x4C42_494F, 1) };
        let _iocp_guard = HandleGuard(iocp);
        if iocp.is_null() {
            errors.push("CreateIoCompletionPort failed".to_string());
        } else {
            const CHUNK: usize = 32 * 1024;
            const IN_FLIGHT: usize = 4;
            let total_size = found_file_size as usize;
            streamed_bytes.resize(total_size, 0u8);

            struct Slot {
                ov: OVERLAPPED,
                offset: usize,
                len: usize,
                buf: Vec<u8>,
                active: bool,
            }
            let mut slots: Vec<Slot> = (0..IN_FLIGHT)
                .map(|_| Slot {
                    ov: OVERLAPPED::default(),
                    offset: 0,
                    len: 0,
                    buf: vec![0u8; CHUNK],
                    active: false,
                })
                .collect();

            let mut next_offset = 0usize;
            let mut in_flight_cnt = 0usize;

            // Issue initial batch
            for (idx, slot) in slots.iter_mut().enumerate() {
                if next_offset >= total_size {
                    break;
                }
                let to_read = (total_size - next_offset).min(CHUNK);
                slot.ov = OVERLAPPED::default();
                slot.ov.Offset = (next_offset as u64 & 0xFFFF_FFFF) as u32;
                slot.ov.OffsetHigh = ((next_offset as u64) >> 32) as u32;
                slot.offset = next_offset;
                slot.len = to_read;
                slot.active = true;

                let mut immediate_bytes = 0u32;
                let ok = unsafe {
                    ReadFile(
                        file_h,
                        slot.buf.as_mut_ptr() as *mut _,
                        to_read as u32,
                        &mut immediate_bytes,
                        &mut slot.ov,
                    )
                };
                if ok == 0 {
                    let err = unsafe { GetLastError() };
                    if err != ERROR_IO_PENDING {
                        errors.push(format!("Overlapped ReadFile[{idx}] failed ({err})"));
                        slot.active = false;
                        break;
                    }
                }
                next_offset += to_read;
                in_flight_cnt += 1;
            }

            while in_flight_cnt > 0 {
                let mut xfer = 0u32;
                let mut key = 0usize;
                let mut ov_ptr: *mut OVERLAPPED = ptr::null_mut();
                let ok = unsafe {
                    GetQueuedCompletionStatus(iocp, &mut xfer, &mut key, &mut ov_ptr, INFINITE)
                };
                if ok == 0 || ov_ptr.is_null() {
                    errors.push(format!("GetQueuedCompletionStatus failed ({})", unsafe {
                        GetLastError()
                    }));
                    break;
                }
                in_flight_cnt -= 1;
                async_chunks += 1;

                if let Some(slot_idx) = slots
                    .iter()
                    .position(|s| s.active && std::ptr::eq(&raw const s.ov, ov_ptr))
                {
                    let copy_len = (xfer as usize).min(slots[slot_idx].len);
                    let off = slots[slot_idx].offset;
                    streamed_bytes[off..off + copy_len]
                        .copy_from_slice(&slots[slot_idx].buf[..copy_len]);
                    slots[slot_idx].active = false;

                    if next_offset < total_size {
                        let to_read = (total_size - next_offset).min(CHUNK);
                        let slot = &mut slots[slot_idx];
                        slot.ov = OVERLAPPED::default();
                        slot.ov.Offset = (next_offset as u64 & 0xFFFF_FFFF) as u32;
                        slot.ov.OffsetHigh = ((next_offset as u64) >> 32) as u32;
                        slot.offset = next_offset;
                        slot.len = to_read;
                        slot.active = true;

                        let mut immediate_bytes = 0u32;
                        let r_ok = unsafe {
                            ReadFile(
                                file_h,
                                slot.buf.as_mut_ptr() as *mut _,
                                to_read as u32,
                                &mut immediate_bytes,
                                &mut slot.ov,
                            )
                        };
                        if r_ok == 0 {
                            let err = unsafe { GetLastError() };
                            if err != ERROR_IO_PENDING {
                                errors.push(format!("Overlapped ReadFile next failed ({err})"));
                                slot.active = false;
                                break;
                            }
                        }
                        next_offset += to_read;
                        in_flight_cnt += 1;
                    }
                } else {
                    errors.push("IOCP returned unmatched OVERLAPPED pointer".to_string());
                    break;
                }
            }
        }
    }

    // 3. Parse and SHA-256 verify streamed PAK
    let mut pak_opt = None;
    let mut pak_sha_hex = String::new();
    let mut pak_entries = 0usize;
    if errors.is_empty() {
        match AssetPack::parse_and_verify(streamed_bytes) {
            Ok(pak) => {
                pak_sha_hex = to_hex(&pak.whole_sha256);
                pak_entries = pak.entries.len();
                pak_opt = Some(pak);
            }
            Err(e) => errors.push(format!("PAK verification failed: {e}")),
        }
    }

    // 4. Negative path-traversal checks (VFS + Win32)
    let traversal_probes = [
        "../secret.txt",
        "textures/../../Windows/win.ini",
        "C:\\Windows\\System32\\drivers\\etc\\hosts",
        "/etc/passwd",
        "meshes\\bad.bin",
    ];
    let mut traversal_rejected = 0usize;
    for probe in traversal_probes {
        if validate_virtual_path(probe).is_err() {
            traversal_rejected += 1;
        }
    }
    let bad_win_path = to_wide(&format!(
        "{}\\__layerbench_nonexistent_dir__\\..\\probe.pak",
        parent_dir.display()
    ));
    let bad_h = unsafe {
        CreateFileW(
            bad_win_path.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            ptr::null_mut(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        )
    };
    let win_neg_ok = if bad_h == INVALID_HANDLE_VALUE {
        let e = unsafe { GetLastError() };
        e == ERROR_FILE_NOT_FOUND || e == ERROR_PATH_NOT_FOUND
    } else {
        unsafe { CloseHandle(bad_h) };
        false
    };
    if traversal_rejected != traversal_probes.len() || !win_neg_ok {
        errors.push("Path traversal negative check failed".to_string());
    }

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = errors.is_empty();

    let mut details = JsonValue::object();
    details.push_field("find_first_entries_seen", JsonValue::from(enum_count));
    details.push_field("pak_size_bytes", JsonValue::from(found_file_size));
    details.push_field("iocp_overlapped_chunks", JsonValue::from(async_chunks));
    details.push_field("pak_entries_verified", JsonValue::from(pak_entries));
    details.push_field("pak_sha256", JsonValue::from(pak_sha_hex.clone()));
    details.push_field(
        "traversal_probes_rejected",
        JsonValue::from(traversal_rejected),
    );
    details.push_field("win32_negative_open_ok", JsonValue::from(win_neg_ok));
    if !errors.is_empty() {
        details.push_field("errors", JsonValue::from(errors.join("; ")));
    }

    let summary = if passed {
        format!(
            "{} KiB streamed ({async_chunks} IOCP chunks), {pak_entries} SHA-256 entries OK",
            found_file_size / 1024
        )
    } else {
        errors.join("; ")
    };

    (
        SuiteResult {
            id: "04_vfs_async_streaming",
            name: "VFS Async Streaming & Integrity",
            passed,
            duration_ms: elapsed_ms,
            summary,
            details,
        },
        pak_opt,
    )
}
