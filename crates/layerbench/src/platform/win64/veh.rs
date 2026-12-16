//! Suite 03: AddVectoredExceptionHandler PAGE_GUARD trap & recovery, read-only fault recovery, and strict W^X check.

use super::ffi::{
    AddVectoredExceptionHandler, EXCEPTION_ACCESS_VIOLATION, EXCEPTION_CONTINUE_EXECUTION,
    EXCEPTION_CONTINUE_SEARCH, EXCEPTION_GUARD_PAGE, EXCEPTION_POINTERS, FlushInstructionCache,
    GetCurrentProcess, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, MEMORY_BASIC_INFORMATION,
    PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_READONLY, PAGE_READWRITE, QpcClock,
    RemoveVectoredExceptionHandler, VirtualAlloc, VirtualFree, VirtualProtect, VirtualQuery,
};
use crate::json::JsonValue;
use crate::platform::SuiteResult;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

static ARMED_GUARD_PAGE: AtomicUsize = AtomicUsize::new(0);
static ARMED_RO_PAGE: AtomicUsize = AtomicUsize::new(0);
static GUARD_FAULTS_CAUGHT: AtomicU32 = AtomicU32::new(0);
static RO_FAULTS_RECOVERED: AtomicU32 = AtomicU32::new(0);
static UNEXPECTED_FAULTS: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn layerbench_veh_handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    if info.is_null() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let rec = unsafe { &*(*info).ExceptionRecord };
    let guard_base = ARMED_GUARD_PAGE.load(Ordering::Acquire);
    let ro_base = ARMED_RO_PAGE.load(Ordering::Acquire);

    if rec.ExceptionCode == EXCEPTION_GUARD_PAGE && guard_base != 0 && rec.NumberParameters >= 2 {
        let fault_addr = rec.ExceptionInformation[1];
        if fault_addr >= guard_base && fault_addr < guard_base + 4096 {
            GUARD_FAULTS_CAUGHT.fetch_add(1, Ordering::SeqCst);
            return EXCEPTION_CONTINUE_EXECUTION;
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

    if (rec.ExceptionCode == EXCEPTION_GUARD_PAGE
        || rec.ExceptionCode == EXCEPTION_ACCESS_VIOLATION)
        && (guard_base != 0 || ro_base != 0)
    {
        UNEXPECTED_FAULTS.fetch_add(1, Ordering::SeqCst);
    }
    EXCEPTION_CONTINUE_SEARCH
}

struct VehRegistration(*mut c_void);

impl Drop for VehRegistration {
    fn drop(&mut self) {
        ARMED_GUARD_PAGE.store(0, Ordering::Release);
        ARMED_RO_PAGE.store(0, Ordering::Release);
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

pub fn run_suite() -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let mut errors = Vec::new();

    GUARD_FAULTS_CAUGHT.store(0, Ordering::SeqCst);
    RO_FAULTS_RECOVERED.store(0, Ordering::SeqCst);
    UNEXPECTED_FAULTS.store(0, Ordering::SeqCst);

    let veh_handle = unsafe { AddVectoredExceptionHandler(1, Some(layerbench_veh_handler)) };
    if veh_handle.is_null() {
        errors.push("AddVectoredExceptionHandler returned null".to_string());
    }
    let _veh_guard = VehRegistration(veh_handle);

    // 1. Two-page allocation: page 1 armed with PAGE_GUARD
    let two_pages = unsafe {
        VirtualAlloc(
            ptr::null_mut(),
            8192,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    let _guard_mem = VirtualAllocGuard { ptr: two_pages };
    let mut guard_val_ok = false;

    if two_pages.is_null() {
        errors.push("VirtualAlloc(8192) failed".to_string());
    } else {
        unsafe {
            let page0 = two_pages as *mut u64;
            let page1 = (two_pages as *mut u8).add(4096) as *mut u64;
            ptr::write_volatile(page0, 0x1122_3344_5566_7788);
            ptr::write_volatile(page1, 0xDEAD_BEEF_CAFE_BABE);

            let mut old_prot = 0u32;
            if VirtualProtect(
                page1 as *mut c_void,
                4096,
                PAGE_READWRITE | PAGE_GUARD,
                &mut old_prot,
            ) == 0
            {
                errors.push("VirtualProtect(PAGE_GUARD) failed".to_string());
            } else {
                ARMED_GUARD_PAGE.store(page1 as usize, Ordering::Release);
                let val = ptr::read_volatile(page1);
                ARMED_GUARD_PAGE.store(0, Ordering::Release);
                guard_val_ok = val == 0xDEAD_BEEF_CAFE_BABE;
            }
        }
    }

    // 2. Read-only page write-trap recovery via VEH -> VirtualProtect(PAGE_READWRITE)
    let ro_page = unsafe {
        VirtualAlloc(
            ptr::null_mut(),
            4096,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    let _ro_mem = VirtualAllocGuard { ptr: ro_page };
    let mut ro_val_ok = false;

    if ro_page.is_null() {
        errors.push("VirtualAlloc(4096) for RO test failed".to_string());
    } else {
        unsafe {
            let slot = ro_page as *mut u64;
            ptr::write_volatile(slot, 0x0000_1111_2222_3333);
            let mut old_prot = 0u32;
            if VirtualProtect(ro_page, 4096, PAGE_READONLY, &mut old_prot) == 0 {
                errors.push("VirtualProtect(PAGE_READONLY) failed".to_string());
            } else {
                ARMED_RO_PAGE.store(ro_page as usize, Ordering::Release);
                ptr::write_volatile(slot, 0x5555_6666_7777_8888);
                ARMED_RO_PAGE.store(0, Ordering::Release);
                ro_val_ok = ptr::read_volatile(slot) == 0x5555_6666_7777_8888;
            }
        }
    }

    // 3. Strict W^X JIT transition check: RW -> write stub -> RX + FlushInstructionCache -> call -> RW
    let code_page = unsafe {
        VirtualAlloc(
            ptr::null_mut(),
            4096,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    let _code_mem = VirtualAllocGuard { ptr: code_page };
    let mut wx_ok = false;
    let mut stub_ret = 0u32;

    if code_page.is_null() {
        errors.push("VirtualAlloc(4096) for W^X test failed".to_string());
    } else {
        // x86_64: mov eax, 0x42544C42; ret
        let stub: [u8; 6] = [0xB8, 0x42, 0x4C, 0x54, 0x42, 0xC3];
        unsafe {
            ptr::copy_nonoverlapping(stub.as_ptr(), code_page as *mut u8, stub.len());
            let mut mbi = MEMORY_BASIC_INFORMATION::default();
            VirtualQuery(
                code_page,
                &mut mbi,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            );
            let rw_before =
                mbi.Protect == PAGE_READWRITE && (mbi.Protect & PAGE_EXECUTE_READWRITE) == 0;

            let mut old_prot = 0u32;
            if VirtualProtect(code_page, 4096, PAGE_EXECUTE_READ, &mut old_prot) != 0 {
                FlushInstructionCache(GetCurrentProcess(), code_page, stub.len());
                VirtualQuery(
                    code_page,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                let rx_now =
                    mbi.Protect == PAGE_EXECUTE_READ && (mbi.Protect & PAGE_EXECUTE_READWRITE) == 0;
                if rw_before && rx_now {
                    let func: unsafe extern "win64" fn() -> u32 =
                        std::mem::transmute::<*mut c_void, _>(code_page);
                    stub_ret = func();
                    wx_ok = stub_ret == 0x4254_4C42;
                }
                let _ = VirtualProtect(code_page, 4096, PAGE_READWRITE, &mut old_prot);
            }
        }
    }

    let guard_hits = GUARD_FAULTS_CAUGHT.load(Ordering::SeqCst);
    let ro_hits = RO_FAULTS_RECOVERED.load(Ordering::SeqCst);
    let unexpected = UNEXPECTED_FAULTS.load(Ordering::SeqCst);

    if guard_hits != 1 || !guard_val_ok {
        errors.push(format!(
            "PAGE_GUARD check failed (hits={guard_hits}, val_ok={guard_val_ok})"
        ));
    }
    if ro_hits != 1 || !ro_val_ok {
        errors.push(format!(
            "RO fault recovery failed (hits={ro_hits}, val_ok={ro_val_ok})"
        ));
    }
    if !wx_ok {
        errors.push(format!(
            "Strict W^X VirtualProtect failed (ret=0x{stub_ret:08x})"
        ));
    }
    if unexpected != 0 {
        errors.push(format!("Unexpected faults observed: {unexpected}"));
    }

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = errors.is_empty();

    let mut details = JsonValue::object();
    details.push_field("guard_faults_caught", JsonValue::from(guard_hits));
    details.push_field("ro_faults_recovered", JsonValue::from(ro_hits));
    details.push_field("wx_transition_ok", JsonValue::from(wx_ok));
    details.push_field(
        "wx_stub_return_hex",
        JsonValue::from(format!("0x{stub_ret:08x}")),
    );
    details.push_field("unhandled_traps", JsonValue::from(unexpected));
    if !errors.is_empty() {
        details.push_field("errors", JsonValue::from(errors.join("; ")));
    }

    let summary = if passed {
        format!(
            "PAGE_GUARD={guard_hits}, RO recover={ro_hits}, W^X RX=0x{stub_ret:08x}, 0 unhandled"
        )
    } else {
        errors.join("; ")
    };

    SuiteResult {
        id: "03_exceptions_veh_guard",
        name: "VEH Guard Faults & W^X",
        passed,
        duration_ms: elapsed_ms,
        summary,
        details,
    }
}
