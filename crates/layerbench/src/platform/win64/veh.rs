//! Suite 03: 1 GiB virtual reservation, W^X, 4-thread PAGE_GUARD re-arm, PAGE_READONLY recovery,
//! stacked VEH priority order, clean unregister, private Heap fragmentation torture, and 64 KiB granularity.

use super::ffi::{
    AddVectoredExceptionHandler, EXCEPTION_ACCESS_VIOLATION, EXCEPTION_CONTINUE_EXECUTION,
    EXCEPTION_CONTINUE_SEARCH, EXCEPTION_GUARD_PAGE, EXCEPTION_POINTERS, FlushInstructionCache,
    GetCurrentProcess, GetSystemInfo, HeapAlloc, HeapCreate, HeapDestroy, HeapFree, HeapReAlloc,
    MEM_COMMIT, MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, MEMORY_BASIC_INFORMATION,
    PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY,
    PAGE_READWRITE, QpcClock, RemoveVectoredExceptionHandler, SYSTEM_INFO, VirtualAlloc,
    VirtualFree, VirtualProtect, VirtualQuery,
};
use crate::json::JsonValue;
use crate::platform::{CheckRecorder, SuiteResult};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::thread;

const GUARD_SLOTS: usize = 4;
static ARMED_GUARD_PAGES: [AtomicUsize; GUARD_SLOTS] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];
static GUARD_SLOT_HITS: [AtomicU32; GUARD_SLOTS] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
static ARMED_RO_PAGE: AtomicUsize = AtomicUsize::new(0);
static RO_FAULTS_RECOVERED: AtomicU32 = AtomicU32::new(0);
static UNEXPECTED_FAULTS: AtomicU32 = AtomicU32::new(0);

static STACK_TEST_PAGE: AtomicUsize = AtomicUsize::new(0);
static STACK_TRACE_LEN: AtomicUsize = AtomicUsize::new(0);
static STACK_TRACE: [AtomicU32; 8] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];

fn push_stack_trace(tag: u32) {
    let idx = STACK_TRACE_LEN.fetch_add(1, Ordering::SeqCst);
    if idx < STACK_TRACE.len() {
        STACK_TRACE[idx].store(tag, Ordering::SeqCst);
    }
}

unsafe extern "system" fn layerbench_veh_handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    if info.is_null() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let rec = unsafe { &*(*info).ExceptionRecord };
    let ro_base = ARMED_RO_PAGE.load(Ordering::Acquire);

    if rec.ExceptionCode == EXCEPTION_GUARD_PAGE && rec.NumberParameters >= 2 {
        let fault_addr = rec.ExceptionInformation[1];
        for slot in 0..GUARD_SLOTS {
            let base = ARMED_GUARD_PAGES[slot].load(Ordering::Acquire);
            if base != 0 && fault_addr >= base && fault_addr < base + 4096 {
                GUARD_SLOT_HITS[slot].fetch_add(1, Ordering::SeqCst);
                return EXCEPTION_CONTINUE_EXECUTION;
            }
        }
    }

    if rec.ExceptionCode == EXCEPTION_ACCESS_VIOLATION && ro_base != 0 && rec.NumberParameters >= 2
    {
        let is_write = rec.ExceptionInformation[0] == 1;
        let fault_addr = rec.ExceptionInformation[1];
        if is_write && fault_addr >= ro_base && fault_addr < ro_base + 4096 {
            let mut old = 0u32;
            let ok =
                unsafe { VirtualProtect(ro_base as *mut c_void, 4096, PAGE_READWRITE, &mut old) };
            if ok != 0 {
                RO_FAULTS_RECOVERED.fetch_add(1, Ordering::SeqCst);
                return EXCEPTION_CONTINUE_EXECUTION;
            }
        }
    }

    let any_armed = ro_base != 0
        || ARMED_GUARD_PAGES
            .iter()
            .any(|p| p.load(Ordering::Relaxed) != 0);
    if (rec.ExceptionCode == EXCEPTION_GUARD_PAGE
        || rec.ExceptionCode == EXCEPTION_ACCESS_VIOLATION)
        && any_armed
        && STACK_TEST_PAGE.load(Ordering::Relaxed) == 0
    {
        UNEXPECTED_FAULTS.fetch_add(1, Ordering::SeqCst);
    }
    EXCEPTION_CONTINUE_SEARCH
}

fn matches_stack_test(info: *mut EXCEPTION_POINTERS) -> bool {
    if info.is_null() {
        return false;
    }
    let target = STACK_TEST_PAGE.load(Ordering::Acquire);
    if target == 0 {
        return false;
    }
    let rec = unsafe { &*(*info).ExceptionRecord };
    rec.ExceptionCode == EXCEPTION_GUARD_PAGE
        && rec.NumberParameters >= 2
        && rec.ExceptionInformation[1] >= target
        && rec.ExceptionInformation[1] < target + 4096
}

unsafe extern "system" fn stack_veh_front(info: *mut EXCEPTION_POINTERS) -> i32 {
    if matches_stack_test(info) {
        push_stack_trace(1);
    }
    EXCEPTION_CONTINUE_SEARCH
}

unsafe extern "system" fn stack_veh_mid(info: *mut EXCEPTION_POINTERS) -> i32 {
    if matches_stack_test(info) {
        push_stack_trace(2);
    }
    EXCEPTION_CONTINUE_SEARCH
}

unsafe extern "system" fn stack_veh_tail(info: *mut EXCEPTION_POINTERS) -> i32 {
    if matches_stack_test(info) {
        push_stack_trace(3);
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    EXCEPTION_CONTINUE_SEARCH
}

struct VehRegistration(*mut c_void);
impl Drop for VehRegistration {
    fn drop(&mut self) {
        for p in &ARMED_GUARD_PAGES {
            p.store(0, Ordering::Release);
        }
        ARMED_RO_PAGE.store(0, Ordering::Release);
        STACK_TEST_PAGE.store(0, Ordering::Release);
        if !self.0.is_null() {
            unsafe {
                RemoveVectoredExceptionHandler(self.0);
            }
        }
    }
}

struct VirtualAllocGuard {
    ptr: *mut c_void,
}
impl Drop for VirtualAllocGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                VirtualFree(self.ptr, 0, MEM_RELEASE);
            }
        }
    }
}

pub fn run_suite(torture: bool) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    for slot in 0..GUARD_SLOTS {
        ARMED_GUARD_PAGES[slot].store(0, Ordering::SeqCst);
        GUARD_SLOT_HITS[slot].store(0, Ordering::SeqCst);
    }
    ARMED_RO_PAGE.store(0, Ordering::SeqCst);
    RO_FAULTS_RECOVERED.store(0, Ordering::SeqCst);
    UNEXPECTED_FAULTS.store(0, Ordering::SeqCst);
    STACK_TEST_PAGE.store(0, Ordering::SeqCst);

    let mut rec = CheckRecorder::with_capacity(9);

    // 1. 1 GiB virtual reservation -> incremental commit -> decommit -> release
    rec.record(
        "virtual_1gib_reserve_commit_decommit",
        "1 GiB Virtual Reserve/Commit/Decommit/Release",
        || {
            const ONE_GIB: usize = 1024 * 1024 * 1024;
            const CHUNK: usize = 64 * 1024;
            let base =
                unsafe { VirtualAlloc(ptr::null_mut(), ONE_GIB, MEM_RESERVE, PAGE_NOACCESS) };
            if base.is_null() {
                return Err("VirtualAlloc(1 GiB MEM_RESERVE) returned null".to_string());
            }
            let _guard = VirtualAllocGuard { ptr: base };
            let mut mbi = MEMORY_BASIC_INFORMATION::default();
            unsafe {
                VirtualQuery(
                    base,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
            }
            if mbi.State != MEM_RESERVE || mbi.RegionSize < ONE_GIB {
                return Err(format!(
                    "Unexpected 1GiB reserve state=0x{:x}, size={}",
                    mbi.State, mbi.RegionSize
                ));
            }
            let offsets = [
                0usize,
                256 * 1024 * 1024,
                512 * 1024 * 1024,
                ONE_GIB - CHUNK,
            ];
            for (idx, off) in offsets.into_iter().enumerate() {
                let target = unsafe { (base as *mut u8).add(off) as *mut c_void };
                let committed = unsafe { VirtualAlloc(target, CHUNK, MEM_COMMIT, PAGE_READWRITE) };
                if committed != target {
                    return Err(format!("Incremental MEM_COMMIT[{idx}] failed"));
                }
                unsafe {
                    let slot = target as *mut u64;
                    ptr::write_volatile(slot, 0xCAFE_0000 + idx as u64);
                    if ptr::read_volatile(slot) != 0xCAFE_0000 + idx as u64 {
                        return Err(format!("Committed readback mismatch[{idx}]"));
                    }
                    if VirtualFree(target, CHUNK, MEM_DECOMMIT) == 0 {
                        return Err(format!("MEM_DECOMMIT[{idx}] failed"));
                    }
                    VirtualQuery(
                        target,
                        &mut mbi,
                        std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                    );
                    if mbi.State != MEM_RESERVE {
                        return Err(format!("Decommitted chunk[{idx}] state=0x{:x}", mbi.State));
                    }
                }
            }
            Ok("1 GiB reserved, 4x64KiB committed/verified/decommitted, 0 leak".to_string())
        },
    );

    // 2. Strict W^X RW -> RX transition & execution
    let mut wx_ret = 0u32;
    rec.record(
        "strict_wx_jit_transition",
        "Strict W^X RW->RX JIT Transition & Execute",
        || {
            let code_page = unsafe {
                VirtualAlloc(
                    ptr::null_mut(),
                    4096,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if code_page.is_null() {
                return Err("VirtualAlloc(W^X) failed".to_string());
            }
            let _code_mem = VirtualAllocGuard { ptr: code_page };
            let stub: [u8; 6] = [0xB8, 0x42, 0x4C, 0x54, 0x42, 0xC3]; // mov eax, 0x42544C42; ret
            unsafe {
                ptr::copy_nonoverlapping(stub.as_ptr(), code_page as *mut u8, stub.len());
                let mut mbi = MEMORY_BASIC_INFORMATION::default();
                VirtualQuery(
                    code_page,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                if mbi.Protect != PAGE_READWRITE || (mbi.Protect & PAGE_EXECUTE_READWRITE) != 0 {
                    return Err(format!("Unexpected pre-WX protect: 0x{:x}", mbi.Protect));
                }
                let mut old = 0u32;
                if VirtualProtect(code_page, 4096, PAGE_EXECUTE_READ, &mut old) == 0 {
                    return Err("VirtualProtect(PAGE_EXECUTE_READ) failed".to_string());
                }
                FlushInstructionCache(GetCurrentProcess(), code_page, stub.len());
                VirtualQuery(
                    code_page,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                if mbi.Protect != PAGE_EXECUTE_READ || (mbi.Protect & PAGE_EXECUTE_READWRITE) != 0 {
                    return Err(format!("Unexpected post-WX protect: 0x{:x}", mbi.Protect));
                }
                let func: unsafe extern "win64" fn() -> u32 =
                    std::mem::transmute::<*mut c_void, _>(code_page);
                wx_ret = func();
                let _ = VirtualProtect(code_page, 4096, PAGE_READWRITE, &mut old);
            }
            if wx_ret != 0x4254_4C42 {
                return Err(format!("W^X stub returned 0x{wx_ret:08x}"));
            }
            Ok(format!("RW->RX->call=0x{wx_ret:08x} (never RWX)"))
        },
    );

    let veh_handle = unsafe { AddVectoredExceptionHandler(1, Some(layerbench_veh_handler)) };
    let _veh_guard = VehRegistration(veh_handle);

    // 3. PAGE_GUARD one-shot auto-clear + re-arm across 4 concurrent threads
    let mut total_guard_hits = 0u32;
    rec.record(
        "page_guard_4thread_rearm",
        "4-Thread PAGE_GUARD Auto-Clear & Re-Arm",
        || {
            if veh_handle.is_null() {
                return Err("VEH registration failed".to_string());
            }
            let cycles = if torture { 8u32 } else { 4u32 };
            let mem = unsafe {
                VirtualAlloc(
                    ptr::null_mut(),
                    GUARD_SLOTS * 4096,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if mem.is_null() {
                return Err("VirtualAlloc(4 guard pages) failed".to_string());
            }
            let _mem_guard = VirtualAllocGuard { ptr: mem };
            let base_usize = mem as usize;

            for (slot, armed) in ARMED_GUARD_PAGES.iter().enumerate() {
                let page_addr = base_usize + slot * 4096;
                unsafe {
                    ptr::write_volatile(page_addr as *mut u64, 0xDEAD_BEEF_0000 + slot as u64);
                }
                armed.store(page_addr, Ordering::Release);
            }

            let ok = thread::scope(|s| {
                let mut hs = Vec::new();
                for (slot, slot_hits) in GUARD_SLOT_HITS.iter().enumerate() {
                    hs.push(s.spawn(move || unsafe {
                        let page_ptr = (base_usize + slot * 4096) as *mut c_void;
                        let data_ptr = page_ptr as *const u64;
                        let expected_val = 0xDEAD_BEEF_0000 + slot as u64;

                        for c in 0..cycles {
                            let mut old = 0u32;
                            if VirtualProtect(page_ptr, 4096, PAGE_READWRITE | PAGE_GUARD, &mut old)
                                == 0
                            {
                                return false;
                            }
                            let v1 = ptr::read_volatile(data_ptr);
                            if v1 != expected_val || slot_hits.load(Ordering::SeqCst) != c + 1 {
                                return false;
                            }
                            // Verify PAGE_GUARD auto-cleared (one-shot): 2nd read must NOT fault
                            let mut mbi = MEMORY_BASIC_INFORMATION::default();
                            VirtualQuery(
                                page_ptr,
                                &mut mbi,
                                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                            );
                            if (mbi.Protect & PAGE_GUARD) != 0 {
                                return false;
                            }
                            let v2 = ptr::read_volatile(data_ptr);
                            if v2 != expected_val || slot_hits.load(Ordering::SeqCst) != c + 1 {
                                return false;
                            }
                        }
                        true
                    }));
                }
                hs.into_iter().all(|h| h.join().unwrap_or(false))
            });

            for slot in 0..GUARD_SLOTS {
                ARMED_GUARD_PAGES[slot].store(0, Ordering::Release);
                total_guard_hits += GUARD_SLOT_HITS[slot].load(Ordering::SeqCst);
            }
            let expected_total = GUARD_SLOTS as u32 * cycles;
            if !ok || total_guard_hits != expected_total {
                return Err(format!(
                    "4-thread PAGE_GUARD failed: ok={ok}, hits={total_guard_hits}/{expected_total}"
                ));
            }
            Ok(format!(
                "4 threads x {cycles} re-arms = {total_guard_hits} one-shot faults recovered"
            ))
        },
    );

    // 4. PAGE_READONLY write fault catch & recovery
    let mut ro_hits = 0u32;
    rec.record(
        "page_readonly_write_recover",
        "PAGE_READONLY Write-Fault Catch & Recovery",
        || {
            let ro_page = unsafe {
                VirtualAlloc(
                    ptr::null_mut(),
                    4096,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if ro_page.is_null() {
                return Err("VirtualAlloc(RO page) failed".to_string());
            }
            let _ro_mem = VirtualAllocGuard { ptr: ro_page };
            unsafe {
                let slot = ro_page as *mut u64;
                ptr::write_volatile(slot, 0x0000_1111_2222_3333);
                let mut old = 0u32;
                if VirtualProtect(ro_page, 4096, PAGE_READONLY, &mut old) == 0 {
                    return Err("VirtualProtect(PAGE_READONLY) failed".to_string());
                }
                ARMED_RO_PAGE.store(ro_page as usize, Ordering::Release);
                ptr::write_volatile(slot, 0x5555_6666_7777_8888);
                ARMED_RO_PAGE.store(0, Ordering::Release);
                let readback = ptr::read_volatile(slot);
                ro_hits = RO_FAULTS_RECOVERED.load(Ordering::SeqCst);
                if ro_hits != 1 || readback != 0x5555_6666_7777_8888 {
                    return Err(format!(
                        "RO recovery failed: hits={ro_hits}, val=0x{readback:x}"
                    ));
                }
            }
            Ok("RO write fault caught -> PAGE_READWRITE -> 0x5555666677778888".to_string())
        },
    );

    // 5 & 6. Stacked VEH handler priority order (First=1 vs First=0) + clean unregister
    let stack_page = unsafe {
        VirtualAlloc(
            ptr::null_mut(),
            4096,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    let _stack_mem = VirtualAllocGuard { ptr: stack_page };
    let mut h_front: *mut c_void = ptr::null_mut();
    let mut h_mid: *mut c_void = ptr::null_mut();
    let mut h_tail: *mut c_void = ptr::null_mut();

    rec.record(
        "veh_stacked_priority_order",
        "Stacked VEH Priority Order (First=1 vs First=0)",
        || {
            if stack_page.is_null() {
                return Err("VirtualAlloc(stack VEH page) failed".to_string());
            }
            h_tail = unsafe { AddVectoredExceptionHandler(0, Some(stack_veh_tail)) };
            h_mid = unsafe { AddVectoredExceptionHandler(1, Some(stack_veh_mid)) };
            h_front = unsafe { AddVectoredExceptionHandler(1, Some(stack_veh_front)) };
            if h_tail.is_null() || h_mid.is_null() || h_front.is_null() {
                return Err("Stacked AddVectoredExceptionHandler returned null".to_string());
            }
            STACK_TRACE_LEN.store(0, Ordering::SeqCst);
            STACK_TEST_PAGE.store(stack_page as usize, Ordering::Release);
            unsafe {
                ptr::write_volatile(stack_page as *mut u64, 0xABCD_1234);
                let mut old = 0u32;
                if VirtualProtect(stack_page, 4096, PAGE_READWRITE | PAGE_GUARD, &mut old) == 0 {
                    return Err("VirtualProtect(stack test guard) failed".to_string());
                }
                let val = ptr::read_volatile(stack_page as *const u64);
                if val != 0xABCD_1234 {
                    return Err("Stack VEH guard read mismatch".to_string());
                }
            }
            STACK_TEST_PAGE.store(0, Ordering::Release);
            let len = STACK_TRACE_LEN.load(Ordering::SeqCst);
            let seq: Vec<u32> = (0..len.min(8))
                .map(|i| STACK_TRACE[i].load(Ordering::SeqCst))
                .collect();
            if seq != [1, 2, 3] {
                return Err(format!(
                    "VEH priority order mismatch: got {seq:?}, want [1, 2, 3]"
                ));
            }
            Ok("First=1 LIFO -> First=0 tail verified ([1, 2, 3])".to_string())
        },
    );

    rec.record(
        "veh_clean_unregister",
        "RemoveVectoredExceptionHandler Clean Unregister",
        || {
            if h_front.is_null() || h_mid.is_null() || h_tail.is_null() {
                return Err("Stacked VEH handles missing".to_string());
            }
            let r_front = unsafe { RemoveVectoredExceptionHandler(h_front) };
            h_front = ptr::null_mut();
            if r_front == 0 {
                return Err("RemoveVectoredExceptionHandler(front) failed".to_string());
            }
            STACK_TRACE_LEN.store(0, Ordering::SeqCst);
            STACK_TEST_PAGE.store(stack_page as usize, Ordering::Release);
            unsafe {
                let mut old = 0u32;
                VirtualProtect(stack_page, 4096, PAGE_READWRITE | PAGE_GUARD, &mut old);
                let _ = ptr::read_volatile(stack_page as *const u64);
            }
            STACK_TEST_PAGE.store(0, Ordering::Release);
            let len = STACK_TRACE_LEN.load(Ordering::SeqCst);
            let seq: Vec<u32> = (0..len.min(8))
                .map(|i| STACK_TRACE[i].load(Ordering::SeqCst))
                .collect();
            let r_mid = unsafe { RemoveVectoredExceptionHandler(h_mid) };
            let r_tail = unsafe { RemoveVectoredExceptionHandler(h_tail) };
            h_mid = ptr::null_mut();
            h_tail = ptr::null_mut();
            if seq != [2, 3] || r_mid == 0 || r_tail == 0 {
                return Err(format!(
                    "Post-unregister trace={seq:?}, rm=({r_front},{r_mid},{r_tail})"
                ));
            }
            Ok("Unregistered front -> trace=[2, 3], all 3 handlers cleanly removed".to_string())
        },
    );
    if !h_front.is_null() {
        unsafe { RemoveVectoredExceptionHandler(h_front) };
    }
    if !h_mid.is_null() {
        unsafe { RemoveVectoredExceptionHandler(h_mid) };
    }
    if !h_tail.is_null() {
        unsafe { RemoveVectoredExceptionHandler(h_tail) };
    }

    // 7. HeapCreate/HeapAlloc/HeapReAlloc/HeapFree fragmentation torture (2,000+ allocs)
    rec.record(
        "private_heap_fragmentation_torture",
        "Private HeapCreate/Alloc/ReAlloc/Free Torture (2,000+)",
        || {
            let heap = unsafe { HeapCreate(0, 256 * 1024, 0) };
            if heap.is_null() {
                return Err("HeapCreate failed".to_string());
            }
            let total_allocs = if torture { 4_000usize } else { 2_000usize };
            let mut rng = crate::math::SplitMix64::new(0x4C42_4845_4150);
            struct Block {
                ptr: *mut u8,
                size: usize,
                tag: u8,
            }
            let mut live: Vec<Block> = Vec::with_capacity(total_allocs);
            let mut ok = true;

            for i in 0..total_allocs {
                let sz = if (i % 23) == 0 {
                    16 + ((rng.next_u64() as usize) % (64 * 1024 - 16))
                } else {
                    16 + ((rng.next_u64() as usize) % 2048)
                };
                let p = unsafe { HeapAlloc(heap, 0, sz) } as *mut u8;
                if p.is_null() {
                    ok = false;
                    break;
                }
                let tag = (i & 0xFF) as u8;
                unsafe {
                    *p = tag;
                    *p.add(sz - 1) = !tag;
                }
                live.push(Block {
                    ptr: p,
                    size: sz,
                    tag,
                });
                // Periodically free older odd blocks to induce heap fragmentation
                if live.len() > 256 && (i & 3) == 1 {
                    let rm_idx = (rng.next_u64() as usize) % (live.len() / 2);
                    let blk = live.swap_remove(rm_idx);
                    unsafe {
                        if *blk.ptr != blk.tag || *blk.ptr.add(blk.size - 1) != !blk.tag {
                            ok = false;
                        }
                        HeapFree(heap, 0, blk.ptr as *mut c_void);
                    }
                }
            }

            // ReAlloc surviving blocks (alternating grow and shrink)
            for (idx, blk) in live.iter_mut().enumerate() {
                let new_sz = if (idx & 1) == 0 {
                    (blk.size * 2).min(64 * 1024)
                } else {
                    (blk.size / 2).max(16)
                };
                let np = unsafe { HeapReAlloc(heap, 0, blk.ptr as *mut c_void, new_sz) } as *mut u8;
                if np.is_null() {
                    ok = false;
                    break;
                }
                unsafe {
                    if *np != blk.tag {
                        ok = false;
                    }
                    *np.add(new_sz - 1) = !blk.tag;
                }
                blk.ptr = np;
                blk.size = new_sz;
            }
            for blk in live {
                unsafe {
                    if *blk.ptr != blk.tag || *blk.ptr.add(blk.size - 1) != !blk.tag {
                        ok = false;
                    }
                    HeapFree(heap, 0, blk.ptr as *mut c_void);
                }
            }
            let destroyed = unsafe { HeapDestroy(heap) != 0 };
            if ok && destroyed {
                Ok(format!(
                    "{total_allocs} mixed 16B-64KiB allocs + ReAlloc + HeapDestroy OK"
                ))
            } else {
                Err(format!(
                    "Heap fragmentation failure (ok={ok}, destroyed={destroyed})"
                ))
            }
        },
    );

    // 8. Aligned 64 KiB allocation granularity check
    rec.record(
        "alloc_granularity_64k_check",
        "64 KiB VirtualAlloc Granularity Alignment",
        || {
            let mut si = SYSTEM_INFO::default();
            unsafe { GetSystemInfo(&mut si) };
            let gran = si.dwAllocationGranularity as usize;
            if gran != 65_536 {
                return Err(format!("Unexpected dwAllocationGranularity={gran}"));
            }
            let mut guards = Vec::with_capacity(4);
            for _ in 0..4 {
                let p = unsafe {
                    VirtualAlloc(
                        ptr::null_mut(),
                        4096,
                        MEM_RESERVE | MEM_COMMIT,
                        PAGE_READWRITE,
                    )
                };
                if p.is_null() || !(p as usize).is_multiple_of(gran) {
                    return Err(format!("Unaligned VirtualAlloc ptr={p:?}"));
                }
                guards.push(VirtualAllocGuard { ptr: p });
            }
            Ok(format!("4 allocations aligned to {gran} B granularity"))
        },
    );

    // 9. Zero unhandled traps audit
    let unexpected = UNEXPECTED_FAULTS.load(Ordering::SeqCst);
    rec.record(
        "zero_unhandled_traps_audit",
        "Zero Unhandled Traps Audit",
        || {
            if unexpected == 0 {
                Ok("0 unexpected/unhandled exceptions".to_string())
            } else {
                Err(format!("Observed {unexpected} unexpected exceptions"))
            }
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();

    let mut details = JsonValue::object();
    details.push_field("guard_faults_caught", JsonValue::from(total_guard_hits));
    details.push_field("ro_faults_recovered", JsonValue::from(ro_hits));
    details.push_field("wx_transition_ok", JsonValue::from(wx_ret == 0x4254_4C42));
    details.push_field(
        "wx_stub_return_hex",
        JsonValue::from(format!("0x{wx_ret:08x}")),
    );
    details.push_field("unhandled_traps", JsonValue::from(unexpected));

    let summary = if passed {
        format!(
            "1GiB VM, 4-thread GUARD={total_guard_hits}, W^X=0x{wx_ret:08x}, {}/{} checks OK",
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    SuiteResult {
        id: "03_exceptions_veh_guard",
        name: "VEH Guard Faults & W^X",
        passed,
        duration_ms: elapsed_ms,
        summary,
        checks: rec.checks,
        details,
    }
}
