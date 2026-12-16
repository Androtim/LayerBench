//! Suite 01: PE64 loader, security flags, `.reloc`, 3-frame `.pdata`, API-Set forwarding, TLS/FLS, and BCrypt entropy.

use super::ffi::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, ERROR_PROC_NOT_FOUND, FlsAlloc, FlsFree,
    FlsGetValue, FlsSetValue, FreeLibrary, GetLastError, GetModuleHandleW, GetProcAddress,
    LoadLibraryW, QpcClock, TlsAlloc, TlsFree, TlsGetValue, TlsSetValue,
    resolve_rtl_lookup_function_entry, to_wide,
};
use crate::json::JsonValue;
use crate::platform::{CheckRecorder, SuiteResult};
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

thread_local! {
    static STATIC_TLS_CELL: Cell<u64> = const { Cell::new(0xA5A5_5A5A_1234_5678) };
}

static FLS_THREAD_DTORS: AtomicUsize = AtomicUsize::new(0);
static FLS_MAIN_DTORS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn fls_destructor(data: *mut c_void) {
    let tag = data as usize;
    if tag == 0 {
        return;
    }
    if tag == 0x9900_9900 {
        FLS_MAIN_DTORS.fetch_add(1, Ordering::SeqCst);
    } else {
        FLS_THREAD_DTORS.fetch_add(1, Ordering::SeqCst);
    }
}

#[inline(never)]
fn unwind_frame_l3(seed: u64) -> (u64, u64) {
    let mut local = [seed, seed.rotate_left(13) ^ 0x55AA_55AA_55AA_55AA];
    std::hint::black_box(&mut local);
    // Non-leaf call ensures compiler emits .pdata RUNTIME_FUNCTION on x64
    let tick = unsafe { super::ffi::GetModuleHandleW(ptr::null()) } as usize as u64;
    let addr = unwind_frame_l3 as *const () as usize as u64;
    (
        addr,
        local[0].wrapping_add(local[1]).wrapping_xor_like(tick),
    )
}

trait XorHelper {
    fn wrapping_xor_like(self, v: u64) -> u64;
}
impl XorHelper for u64 {
    fn wrapping_xor_like(self, v: u64) -> u64 {
        self ^ (v & 0xFFFF)
    }
}

#[inline(never)]
fn unwind_frame_l2(seed: u64) -> ([u64; 2], u64) {
    let mut frame_buf = [seed ^ 0x1111, seed.wrapping_mul(3)];
    std::hint::black_box(&mut frame_buf);
    let (a3, sum) = std::hint::black_box(unwind_frame_l3(frame_buf[0] ^ frame_buf[1]));
    let a2 = unwind_frame_l2 as *const () as usize as u64;
    ([a2, a3], sum.wrapping_add(1))
}

#[inline(never)]
fn unwind_frame_l1(seed: u64) -> ([u64; 3], u64) {
    let mut frame_buf = [seed, 0x9e37_79b9_7f4a_7c15];
    std::hint::black_box(&mut frame_buf);
    let ([a2, a3], sum) = std::hint::black_box(unwind_frame_l2(frame_buf[0].wrapping_add(7)));
    let a1 = unwind_frame_l1 as *const () as usize as u64;
    ([a1, a2, a3], sum.wrapping_add(frame_buf[1]))
}

#[derive(Clone, Copy, Default)]
struct PeHeaderSnapshot {
    live_base: u64,
    preferred_base: u64,
    size_of_image: u32,
    dll_chars: u16,
    num_data_dirs: u32,
    reloc_rva: u32,
    reloc_size: u32,
}

unsafe fn read_live_pe64() -> Result<PeHeaderSnapshot, String> {
    let hmod = unsafe { GetModuleHandleW(ptr::null()) };
    let live_base = hmod as usize as u64;
    if live_base == 0 || (live_base & 0xFFFF) != 0 {
        return Err(format!("Unaligned or null module base: 0x{live_base:016x}"));
    }
    let base_ptr = hmod as *const u8;
    let e_magic = unsafe { u16::from_le_bytes([*base_ptr, *base_ptr.add(1)]) };
    let e_lfanew = unsafe {
        u32::from_le_bytes([
            *base_ptr.add(0x3C),
            *base_ptr.add(0x3D),
            *base_ptr.add(0x3E),
            *base_ptr.add(0x3F),
        ])
    } as usize;
    if e_magic != 0x5A4D || e_lfanew >= 0x1000 {
        return Err("Invalid DOS MZ header or e_lfanew".to_string());
    }
    let nt = unsafe { base_ptr.add(e_lfanew) };
    let pe_sig = unsafe { u32::from_le_bytes([*nt, *nt.add(1), *nt.add(2), *nt.add(3)]) };
    let opt = unsafe { nt.add(24) };
    let opt_magic = unsafe { u16::from_le_bytes([*opt, *opt.add(1)]) };
    if pe_sig != 0x0000_4550 || opt_magic != 0x020B {
        return Err(format!(
            "Invalid PE64 signature/magic: sig=0x{pe_sig:08x}, opt=0x{opt_magic:04x}"
        ));
    }
    let preferred_base = unsafe { u64::from_le_bytes(*(opt.add(24) as *const [u8; 8])) };
    let size_of_image = unsafe { u32::from_le_bytes(*(opt.add(56) as *const [u8; 4])) };
    let dll_chars = unsafe { u16::from_le_bytes(*(opt.add(70) as *const [u8; 2])) };
    let num_data_dirs = unsafe { u32::from_le_bytes(*(opt.add(108) as *const [u8; 4])) };
    let (reloc_rva, reloc_size) = if num_data_dirs > 5 {
        let dir5 = unsafe { opt.add(112 + 5 * 8) };
        let rva = unsafe { u32::from_le_bytes(*(dir5 as *const [u8; 4])) };
        let sz = unsafe { u32::from_le_bytes(*(dir5.add(4) as *const [u8; 4])) };
        (rva, sz)
    } else {
        (0, 0)
    };
    Ok(PeHeaderSnapshot {
        live_base,
        preferred_base,
        size_of_image,
        dll_chars,
        num_data_dirs,
        reloc_rva,
        reloc_size,
    })
}

pub fn run_suite(torture: bool) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let mut rec = CheckRecorder::with_capacity(10);

    let mut pe_snap = PeHeaderSnapshot::default();
    rec.record(
        "pe64_live_base_signature",
        "PE64 Live Image Base & Header",
        || {
            pe_snap = unsafe { read_live_pe64()? };
            Ok(format!(
                "base=0x{:016x}, image={} KiB, reloc={}",
                pe_snap.live_base,
                pe_snap.size_of_image / 1024,
                pe_snap.live_base != pe_snap.preferred_base
            ))
        },
    );

    rec.record(
        "pe64_security_flags",
        "DYNAMIC_BASE + NX_COMPAT + HIGH_ENTROPY_VA",
        || {
            let dyn_base = (pe_snap.dll_chars & 0x0040) != 0;
            let nx = (pe_snap.dll_chars & 0x0100) != 0;
            let high_ent = (pe_snap.dll_chars & 0x0020) != 0;
            if dyn_base && nx && high_ent {
                Ok(format!("DllCharacteristics=0x{:04x} (all 3 flags set)", pe_snap.dll_chars))
            } else {
                Err(format!(
                    "Missing PE security flag(s) in 0x{:04x}: dyn={dyn_base}, nx={nx}, high_ent={high_ent}",
                    pe_snap.dll_chars
                ))
            }
        },
    );

    rec.record(
        "pe64_reloc_directory",
        ".reloc Directory Bounds & Walk",
        || {
            if pe_snap.live_base == 0 || pe_snap.num_data_dirs <= 5 || pe_snap.reloc_rva == 0 {
                return Err("Missing PE64 .reloc data directory".to_string());
            }
            let end_rva = pe_snap
                .reloc_rva
                .checked_add(pe_snap.reloc_size)
                .ok_or_else(|| ".reloc RVA overflow".to_string())?;
            if pe_snap.reloc_size < 8 || end_rva > pe_snap.size_of_image {
                return Err(format!(
                    ".reloc out of bounds: rva=0x{:x}, size={}, img={}",
                    pe_snap.reloc_rva, pe_snap.reloc_size, pe_snap.size_of_image
                ));
            }
            let reloc_ptr = (pe_snap.live_base as usize + pe_snap.reloc_rva as usize) as *const u8;
            let page_rva = unsafe { u32::from_le_bytes(*(reloc_ptr as *const [u8; 4])) };
            let block_sz = unsafe { u32::from_le_bytes(*(reloc_ptr.add(4) as *const [u8; 4])) };
            if block_sz < 8 || block_sz > pe_snap.reloc_size {
                return Err(format!("Invalid .reloc first block size {block_sz}"));
            }
            Ok(format!(
                "rva=0x{:x}, size={} B, first_page=0x{:x} ({} entries)",
                pe_snap.reloc_rva,
                pe_snap.reloc_size,
                page_rva,
                (block_sz - 8) / 2
            ))
        },
    );

    let mut unwind_span = String::new();
    let mut probe_sum = 0u64;
    rec.record(
        "pdata_3frame_unwind",
        "3-Frame .pdata RtlLookupFunctionEntry",
        || {
            let ([a1, a2, a3], sum) = std::hint::black_box(unwind_frame_l1(42));
            probe_sum = sum;
            let rtl_lookup = resolve_rtl_lookup_function_entry()
                .ok_or_else(|| "RtlLookupFunctionEntry symbol missing".to_string())?;
            let mut ranges = Vec::with_capacity(3);
            for (idx, addr) in [a1, a2, a3].into_iter().enumerate() {
                let mut img_base = 0u64;
                let rf = unsafe { rtl_lookup(addr, &mut img_base, ptr::null_mut()) };
                if rf.is_null() || img_base != pe_snap.live_base {
                    return Err(format!(
                        "Frame {idx} .pdata lookup returned null or wrong base"
                    ));
                }
                let entry = unsafe { &*rf };
                let rva = (addr - img_base) as u32;
                if rva < entry.BeginAddress
                    || rva >= entry.EndAddress
                    || entry.UnwindInfoAddress == 0
                {
                    return Err(format!("Frame {idx} invalid RUNTIME_FUNCTION range"));
                }
                let uw_ver = unsafe {
                    *((img_base as usize + entry.UnwindInfoAddress as usize) as *const u8)
                } & 0x07;
                if uw_ver != 1 && uw_ver != 2 {
                    return Err(format!(
                        "Frame {idx} unexpected UNWIND_INFO version {uw_ver}"
                    ));
                }
                ranges.push(format!(
                    "0x{:x}..0x{:x}",
                    entry.BeginAddress, entry.EndAddress
                ));
            }
            unwind_span = ranges.join(",");
            Ok(format!("3 frames verified [{unwind_span}]"))
        },
    );

    rec.record(
        "loadlibrary_apiset_forwarding",
        "LoadLibraryW, Forwarding & API-Set",
        || {
            let pairs = [
                ("kernel32.dll", b"GetTickCount64\0".as_slice()),
                ("kernel32.dll", b"HeapAlloc\0".as_slice()), // forwards to ntdll!RtlAllocateHeap
                ("bcrypt.dll", b"BCryptGenRandom\0".as_slice()),
                ("user32.dll", b"GetSystemMetrics\0".as_slice()),
            ];
            let mut resolved = 0usize;
            for (dll, sym) in pairs {
                let w = to_wide(dll);
                let h = unsafe { LoadLibraryW(w.as_ptr()) };
                if h.is_null() {
                    return Err(format!("LoadLibraryW({dll}) failed"));
                }
                let p = unsafe { GetProcAddress(h, sym.as_ptr() as *const i8) };
                unsafe { FreeLibrary(h) };
                if p.is_null() {
                    return Err(format!("GetProcAddress({dll}) failed"));
                }
                resolved += 1;
            }
            // API-Set resolution check (`api-ms-win-core-synch-l1-2-0.dll` -> `kernelbase.dll`)
            let mut apiset_hit = None;
            for dll in ["api-ms-win-core-synch-l1-2-0.dll", "kernelbase.dll"] {
                let w = to_wide(dll);
                let h = unsafe { LoadLibraryW(w.as_ptr()) };
                if !h.is_null() {
                    let p = unsafe { GetProcAddress(h, c"WaitOnAddress".as_ptr()) };
                    unsafe { FreeLibrary(h) };
                    if !p.is_null() {
                        apiset_hit = Some(dll);
                        resolved += 1;
                        break;
                    }
                }
            }
            let apiset_name =
                apiset_hit.ok_or_else(|| "API-Set WaitOnAddress resolution failed".to_string())?;
            Ok(format!("{resolved}/5 symbols OK (synch via {apiset_name})"))
        },
    );

    rec.record(
        "loadlibrary_negative_missing",
        "Missing DLL / Missing Export Errors",
        || {
            let missing_dll = to_wide("layerbench_definitely_missing_module_xyz.dll");
            let h_bad = unsafe { LoadLibraryW(missing_dll.as_ptr()) };
            let err_dll = unsafe { GetLastError() };
            if !h_bad.is_null() {
                unsafe { FreeLibrary(h_bad) };
                return Err("Missing DLL unexpectedly loaded".to_string());
            }
            let k32 = unsafe { GetModuleHandleW(to_wide("kernel32.dll").as_ptr()) };
            let p_bad = unsafe { GetProcAddress(k32, c"LayerBenchMissingExport_999".as_ptr()) };
            let err_proc = unsafe { GetLastError() };
            if !p_bad.is_null() || err_dll == 0 || err_proc != ERROR_PROC_NOT_FOUND {
                return Err(format!(
                    "Unexpected negative loader result: err_dll={err_dll}, err_proc={err_proc}"
                ));
            }
            Ok(format!(
                "missing_dll err={err_dll}, missing_proc err={err_proc}"
            ))
        },
    );

    rec.record(
        "tls_alloc_worker_threads",
        "Dynamic TlsAlloc/Set/Get/Free Across Threads",
        || {
            let slot = unsafe { TlsAlloc() };
            if slot == u32::MAX {
                return Err("TlsAlloc failed".to_string());
            }
            let workers = if torture { 12usize } else { 6usize };
            let mut handles = Vec::with_capacity(workers);
            for tid in 0..workers {
                handles.push(thread::spawn(move || unsafe {
                    if !TlsGetValue(slot).is_null() {
                        return false;
                    }
                    let tok = ((tid + 1) * 0x2040) as *mut c_void;
                    TlsSetValue(slot, tok) != 0 && TlsGetValue(slot) == tok
                }));
            }
            let mut ok = true;
            for h in handles {
                ok &= h.join().unwrap_or(false);
            }
            let freed = unsafe { TlsFree(slot) != 0 };
            if ok && freed {
                Ok(format!("slot={slot}, {workers} workers isolated & freed"))
            } else {
                Err(format!(
                    "TlsAlloc worker isolation failed (ok={ok}, freed={freed})"
                ))
            }
        },
    );

    let mut fls_total = 0usize;
    rec.record(
        "fls_multithread_destructor_order",
        "FlsAlloc Multi-Thread Destructor Ordering (>=5 Threads)",
        || {
            FLS_THREAD_DTORS.store(0, Ordering::SeqCst);
            FLS_MAIN_DTORS.store(0, Ordering::SeqCst);
            let slot = unsafe { FlsAlloc(Some(fls_destructor)) };
            if slot == u32::MAX {
                return Err("FlsAlloc failed".to_string());
            }
            let workers = if torture { 10usize } else { 6usize };
            let mut handles = Vec::with_capacity(workers);
            for tid in 0..workers {
                handles.push(thread::spawn(move || unsafe {
                    let tok = ((tid + 1) * 0x1010) as *mut c_void;
                    FlsSetValue(slot, tok) != 0 && FlsGetValue(slot) == tok
                }));
            }
            let mut workers_ok = true;
            for h in handles {
                workers_ok &= h.join().unwrap_or(false);
            }
            let on_exit = FLS_THREAD_DTORS.load(Ordering::SeqCst);
            let main_ok = unsafe {
                let main_tok = 0x9900_9900usize as *mut c_void;
                FlsSetValue(slot, main_tok) != 0 && FlsGetValue(slot) == main_tok
            };
            let freed = unsafe { FlsFree(slot) != 0 };
            let on_free = FLS_MAIN_DTORS.load(Ordering::SeqCst);
            fls_total = on_exit + on_free;

            if workers_ok && main_ok && freed && on_exit == workers && on_free >= 1 {
                Ok(format!(
                    "{on_exit}/{workers} thread-exit dtors before FlsFree + {on_free} on FlsFree"
                ))
            } else {
                Err(format!(
                    "FLS dtor mismatch: exit={on_exit}/{workers}, free={on_free}, ok={workers_ok}/{main_ok}/{freed}"
                ))
            }
        },
    );

    rec.record(
        "bcrypt_entropy_statistical",
        "BCryptGenRandom Statistical Entropy",
        || {
            let len = if torture { 4096usize } else { 1024usize };
            let mut a = vec![0u8; len];
            let mut b = vec![0u8; len];
            let sa = unsafe {
                BCryptGenRandom(
                    ptr::null_mut(),
                    a.as_mut_ptr(),
                    len as u32,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                )
            };
            let sb = unsafe {
                BCryptGenRandom(
                    ptr::null_mut(),
                    b.as_mut_ptr(),
                    len as u32,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                )
            };
            if sa != 0 || sb != 0 || a == b {
                return Err(format!("BCryptGenRandom failed: sa={sa}, sb={sb}"));
            }
            let mut counts = [0u32; 256];
            let mut ones = 0usize;
            for &byte in &a {
                counts[byte as usize] += 1;
                ones += byte.count_ones() as usize;
            }
            let distinct = counts.iter().filter(|&&c| c > 0).count();
            let bit_ratio = (ones as f64) / ((len * 8) as f64);
            let entropy: f64 = counts
                .iter()
                .filter(|&&c| c > 0)
                .map(|&c| {
                    let p = (c as f64) / (len as f64);
                    -p * p.log2()
                })
                .sum();
            if distinct < 220 || !(0.42..=0.58).contains(&bit_ratio) || entropy < 7.5 {
                return Err(format!(
                    "Weak entropy: distinct={distinct}/256, bits1={bit_ratio:.3}, H={entropy:.3}"
                ));
            }
            Ok(format!(
                "{len}B distinct={distinct}/256, H={entropy:.3} bits/B, ones={bit_ratio:.3}"
            ))
        },
    );

    rec.record(
        "static_tls_isolation",
        "Static thread_local! TLS Isolation",
        || {
            let workers = 6usize;
            let mut handles = Vec::with_capacity(workers);
            for tid in 0..workers {
                handles.push(thread::spawn(move || {
                    let initial = STATIC_TLS_CELL.with(Cell::get);
                    let expected = 0xA5A5_5A5A_1234_5678u64;
                    STATIC_TLS_CELL.with(|c| c.set(expected ^ ((tid as u64) + 1)));
                    let after = STATIC_TLS_CELL.with(Cell::get);
                    initial == expected && after == (expected ^ ((tid as u64) + 1))
                }));
            }
            let all_ok = handles.into_iter().all(|h| h.join().unwrap_or(false));
            if all_ok {
                Ok(format!("{workers} threads isolated cleanly"))
            } else {
                Err("Static thread_local! corruption".to_string())
            }
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();

    let mut details = JsonValue::object();
    details.push_field(
        "live_image_base_hex",
        JsonValue::from(format!("0x{:016x}", pe_snap.live_base)),
    );
    details.push_field(
        "preferred_image_base_hex",
        JsonValue::from(format!("0x{:016x}", pe_snap.preferred_base)),
    );
    details.push_field(
        "aslr_relocated",
        JsonValue::from(pe_snap.live_base != pe_snap.preferred_base),
    );
    details.push_field(
        "dynamic_base_flag",
        JsonValue::from((pe_snap.dll_chars & 0x0040) != 0),
    );
    details.push_field(
        "nx_compat_flag",
        JsonValue::from((pe_snap.dll_chars & 0x0100) != 0),
    );
    details.push_field(
        "high_entropy_va_flag",
        JsonValue::from((pe_snap.dll_chars & 0x0020) != 0),
    );
    details.push_field("size_of_image", JsonValue::from(pe_snap.size_of_image));
    details.push_field(
        "reloc_rva_hex",
        JsonValue::from(format!("0x{:x}", pe_snap.reloc_rva)),
    );
    details.push_field("reloc_size_bytes", JsonValue::from(pe_snap.reloc_size));
    details.push_field("unwind_rva_ranges", JsonValue::from(unwind_span));
    details.push_field("fls_destructor_calls", JsonValue::from(fls_total));
    details.push_field("probe_checksum", JsonValue::from(probe_sum));

    let summary = if passed {
        format!(
            "base=0x{:x}, {}/{} checks OK (3-frame .pdata, FLS dtors={fls_total})",
            pe_snap.live_base,
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    SuiteResult {
        id: "01_pe64_loader_tls",
        name: "PE64 Loader, .pdata & TLS/FLS",
        passed,
        duration_ms: elapsed_ms,
        summary,
        checks: rec.checks,
        details,
    }
}
