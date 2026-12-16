//! Suite 01: PE64 ASLR, `.pdata` stack unwind lookup, static/dynamic TLS & FLS, LoadLibraryW, and BCryptGenRandom.

use super::ffi::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, FlsAlloc, FlsFree, FlsGetValue, FlsSetValue,
    FreeLibrary, GetModuleHandleW, GetProcAddress, LoadLibraryW, QpcClock, TlsAlloc, TlsFree,
    TlsGetValue, TlsSetValue, resolve_rtl_lookup_function_entry, to_wide,
};
use crate::json::JsonValue;
use crate::platform::SuiteResult;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

thread_local! {
    static STATIC_TLS_CELL: Cell<u64> = const { Cell::new(0xA5A5_5A5A_1234_5678) };
}

static FLS_DTOR_INVOCATIONS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn fls_destructor(data: *mut c_void) {
    if !data.is_null() {
        FLS_DTOR_INVOCATIONS.fetch_add(1, Ordering::SeqCst);
    }
}

#[inline(never)]
fn non_leaf_unwind_probe(seed: u64) -> u64 {
    let mut stack_buf = [seed, seed ^ 0x9e37_79b9_7f4a_7c15];
    std::hint::black_box(&mut stack_buf);
    stack_buf[0].wrapping_add(stack_buf[1])
}

pub fn run_suite() -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    let mut errors = Vec::new();

    // 1. Live ASLR PE64 header & characteristics inspection
    let hmod = unsafe { GetModuleHandleW(ptr::null()) };
    let live_base = hmod as usize as u64;
    let mut preferred_base = 0u64;
    let mut size_of_image = 0u32;
    let mut dll_chars = 0u16;
    let mut pe_valid = false;
    if live_base != 0 && (live_base & 0xFFFF) == 0 {
        unsafe {
            let base_ptr = hmod as *const u8;
            let e_magic = u16::from_le_bytes([*base_ptr, *base_ptr.add(1)]);
            let e_lfanew = u32::from_le_bytes([
                *base_ptr.add(0x3C),
                *base_ptr.add(0x3D),
                *base_ptr.add(0x3E),
                *base_ptr.add(0x3F),
            ]) as usize;
            if e_magic == 0x5A4D && e_lfanew < 0x1000 {
                let nt = base_ptr.add(e_lfanew);
                let pe_sig = u32::from_le_bytes([*nt, *nt.add(1), *nt.add(2), *nt.add(3)]);
                let opt = nt.add(24);
                let opt_magic = u16::from_le_bytes([*opt, *opt.add(1)]);
                if pe_sig == 0x0000_4550 && opt_magic == 0x020B {
                    pe_valid = true;
                    preferred_base = u64::from_le_bytes(*(opt.add(24) as *const [u8; 8]));
                    size_of_image = u32::from_le_bytes(*(opt.add(56) as *const [u8; 4]));
                    dll_chars = u16::from_le_bytes(*(opt.add(70) as *const [u8; 2]));
                }
            }
        }
    }
    if !pe_valid {
        errors.push("Invalid live PE64 optional header".to_string());
    }
    let dynamic_base_flag = (dll_chars & 0x0040) != 0;
    let nx_compat_flag = (dll_chars & 0x0100) != 0;
    let aslr_relocated = live_base != preferred_base;

    // 2. .pdata stack unwind lookup via RtlLookupFunctionEntry
    let probe_val = std::hint::black_box(non_leaf_unwind_probe(42));
    let mut unwind_found = false;
    let mut unwind_rva_begin = 0u32;
    let mut unwind_rva_end = 0u32;
    if let Some(rtl_lookup) = resolve_rtl_lookup_function_entry() {
        for fn_addr in [
            non_leaf_unwind_probe as *const () as usize as u64,
            run_suite as *const () as usize as u64,
        ] {
            let mut img_base = 0u64;
            let rf = unsafe { rtl_lookup(fn_addr, &mut img_base, ptr::null_mut()) };
            if !rf.is_null() && img_base == live_base {
                let entry = unsafe { &*rf };
                let rva = (fn_addr - img_base) as u32;
                if rva >= entry.BeginAddress
                    && rva < entry.EndAddress
                    && entry.UnwindInfoAddress != 0
                {
                    unwind_found = true;
                    unwind_rva_begin = entry.BeginAddress;
                    unwind_rva_end = entry.EndAddress;
                    break;
                }
            }
        }
    } else {
        errors.push("RtlLookupFunctionEntry not found".to_string());
    }
    if !unwind_found {
        errors.push(".pdata RtlLookupFunctionEntry lookup failed".to_string());
    }

    // 3. Static TLS + Dynamic TlsAlloc + FlsAlloc thread lifecycle
    let tls_slot = unsafe { TlsAlloc() };
    let fls_slot = unsafe { FlsAlloc(Some(fls_destructor)) };
    FLS_DTOR_INVOCATIONS.store(0, Ordering::SeqCst);

    if tls_slot == u32::MAX {
        errors.push("TlsAlloc failed".to_string());
    }
    if fls_slot == u32::MAX {
        errors.push("FlsAlloc failed".to_string());
    }

    let worker_count = 4usize;
    let mut static_tls_ok = true;
    let mut dynamic_tls_ok = true;
    if tls_slot != u32::MAX && fls_slot != u32::MAX {
        let mut handles = Vec::with_capacity(worker_count);
        for tid in 0..worker_count {
            handles.push(thread::spawn(move || {
                // Static TLS verification
                let initial = STATIC_TLS_CELL.with(|c| c.get());
                let expected = 0xA5A5_5A5A_1234_5678u64;
                STATIC_TLS_CELL.with(|c| c.set(expected ^ ((tid as u64) + 1)));
                let mutated = STATIC_TLS_CELL.with(|c| c.get());
                let s_ok = initial == expected && mutated == (expected ^ ((tid as u64) + 1));

                // Dynamic TLS & FLS verification
                let token = ((tid + 1) * 0x1010) as *mut c_void;
                let d_ok = unsafe {
                    TlsSetValue(tls_slot, token) != 0
                        && FlsSetValue(fls_slot, token) != 0
                        && TlsGetValue(tls_slot) == token
                        && FlsGetValue(fls_slot) == token
                };
                (s_ok, d_ok)
            }));
        }
        for h in handles {
            match h.join() {
                Ok((s_ok, d_ok)) => {
                    static_tls_ok &= s_ok;
                    dynamic_tls_ok &= d_ok;
                }
                Err(_) => {
                    static_tls_ok = false;
                    dynamic_tls_ok = false;
                }
            }
        }

        // Also test main thread FLS entry freed by FlsFree
        unsafe {
            let main_token = 0x9900usize as *mut c_void;
            if FlsSetValue(fls_slot, main_token) == 0 || FlsGetValue(fls_slot) != main_token {
                dynamic_tls_ok = false;
            }
            if FlsFree(fls_slot) == 0 {
                errors.push("FlsFree failed".to_string());
            }
            if TlsFree(tls_slot) == 0 {
                errors.push("TlsFree failed".to_string());
            }
        }
    }
    let fls_dtor_count = FLS_DTOR_INVOCATIONS.load(Ordering::SeqCst);
    if !static_tls_ok {
        errors.push("Static TLS isolation failed".to_string());
    }
    if !dynamic_tls_ok {
        errors.push("Dynamic TLS/FLS verification failed".to_string());
    }
    if fls_dtor_count < worker_count {
        errors.push(format!(
            "FLS destructor callbacks ({fls_dtor_count}) < workers ({worker_count})"
        ));
    }

    // 4. LoadLibraryW / GetProcAddress resolution
    let mut resolved_syms = 0u32;
    for (dll, sym) in [
        ("kernel32.dll", b"GetTickCount64\0".as_slice()),
        ("bcrypt.dll", b"BCryptGenRandom\0".as_slice()),
        ("user32.dll", b"GetSystemMetrics\0".as_slice()),
    ] {
        let w = to_wide(dll);
        let h = unsafe { LoadLibraryW(w.as_ptr()) };
        if !h.is_null() {
            let p = unsafe { GetProcAddress(h, sym.as_ptr() as *const i8) };
            if !p.is_null() {
                resolved_syms += 1;
            }
            unsafe { FreeLibrary(h) };
        }
    }
    if resolved_syms != 3 {
        errors.push(format!(
            "LoadLibraryW/GetProcAddress resolved {resolved_syms}/3"
        ));
    }

    // 5. BCryptGenRandom OS entropy
    let mut rand_a = [0u8; 64];
    let mut rand_b = [0u8; 64];
    let st_a = unsafe {
        BCryptGenRandom(
            ptr::null_mut(),
            rand_a.as_mut_ptr(),
            rand_a.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    let st_b = unsafe {
        BCryptGenRandom(
            ptr::null_mut(),
            rand_b.as_mut_ptr(),
            rand_b.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    let entropy_ok = st_a == 0
        && st_b == 0
        && rand_a.iter().any(|&b| b != 0)
        && rand_b.iter().any(|&b| b != 0)
        && rand_a != rand_b;
    if !entropy_ok {
        errors.push(format!(
            "BCryptGenRandom check failed (st_a={st_a}, st_b={st_b})"
        ));
    }

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = errors.is_empty();

    let mut details = JsonValue::object();
    details.push_field(
        "live_image_base_hex",
        JsonValue::from(format!("0x{live_base:016x}")),
    );
    details.push_field(
        "preferred_image_base_hex",
        JsonValue::from(format!("0x{preferred_base:016x}")),
    );
    details.push_field("aslr_relocated", JsonValue::from(aslr_relocated));
    details.push_field("dynamic_base_flag", JsonValue::from(dynamic_base_flag));
    details.push_field("nx_compat_flag", JsonValue::from(nx_compat_flag));
    details.push_field("size_of_image", JsonValue::from(size_of_image));
    details.push_field("pdata_unwind_found", JsonValue::from(unwind_found));
    details.push_field(
        "unwind_rva_range",
        JsonValue::from(format!("0x{unwind_rva_begin:x}..0x{unwind_rva_end:x}")),
    );
    details.push_field("fls_destructor_calls", JsonValue::from(fls_dtor_count));
    details.push_field("resolved_dll_symbols", JsonValue::from(resolved_syms));
    details.push_field("bcrypt_entropy_ok", JsonValue::from(entropy_ok));
    details.push_field("probe_checksum", JsonValue::from(probe_val));
    if !errors.is_empty() {
        details.push_field("errors", JsonValue::from(errors.join("; ")));
    }

    let summary = if passed {
        format!("base=0x{live_base:x}, .pdata OK, FLS dtors={fls_dtor_count}, BCrypt OK")
    } else {
        errors.join("; ")
    };

    SuiteResult {
        id: "01_pe64_loader_tls",
        name: "PE64 Loader, .pdata & TLS/FLS",
        passed,
        duration_ms: elapsed_ms,
        summary,
        details,
    }
}
