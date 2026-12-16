//! Suite 02: CPU topology, 2x oversubscription, SRWLock, ConditionVariable, WaitOnAddress,
//! WaitForMultipleObjects, Semaphore ring, QPC cross-thread monotonicity, WaitableTimer, and 64+ TLS burst.

use super::ffi::{
    AcquireSRWLockExclusive, AcquireSRWLockShared, CONDITION_VARIABLE,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CloseHandle, CreateEventW, CreateSemaphoreW,
    CreateWaitableTimerExW, ERROR_INSUFFICIENT_BUFFER, ERROR_TIMEOUT, ERROR_TOO_MANY_POSTS,
    GetLastError, GetSystemInfo, HANDLE, INFINITE, InitializeConditionVariable, InitializeSRWLock,
    QpcClock, ReleaseSRWLockExclusive, ReleaseSRWLockShared, ReleaseSemaphore, ResetEvent, SRWLOCK,
    SYSTEM_INFO, SetEvent, SetWaitableTimer, SleepConditionVariableSRW, SwitchToThread,
    TIMER_ALL_ACCESS, TlsAlloc, TlsFree, TlsGetValue, TlsSetValue, WAIT_OBJECT_0, WAIT_TIMEOUT,
    WaitForMultipleObjects, WaitForSingleObject, WaitOnAddressFns, WakeAllConditionVariable,
    WakeConditionVariable, resolve_get_logical_processor_info_ex,
};
use crate::json::JsonValue;
use crate::platform::{CheckRecorder, SuiteResult};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::thread;

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct RingState {
    buf: [u64; 16],
    head: usize,
    tail: usize,
    count: usize,
    done: bool,
}

struct BoundedRing {
    lock: SRWLOCK,
    not_full: CONDITION_VARIABLE,
    not_empty: CONDITION_VARIABLE,
    state: UnsafeCell<RingState>,
}

unsafe impl Send for BoundedRing {}
unsafe impl Sync for BoundedRing {}

impl BoundedRing {
    fn new() -> Self {
        let mut s = Self {
            lock: SRWLOCK::default(),
            not_full: CONDITION_VARIABLE::default(),
            not_empty: CONDITION_VARIABLE::default(),
            state: UnsafeCell::new(RingState {
                buf: [0; 16],
                head: 0,
                tail: 0,
                count: 0,
                done: false,
            }),
        };
        unsafe {
            InitializeSRWLock(&mut s.lock);
            InitializeConditionVariable(&mut s.not_full);
            InitializeConditionVariable(&mut s.not_empty);
        }
        s
    }
}

struct SharedCounterPair {
    lock: SRWLOCK,
    data: UnsafeCell<(u64, u64)>,
}
unsafe impl Send for SharedCounterPair {}
unsafe impl Sync for SharedCounterPair {}

pub fn run_suite(torture: bool) -> (SuiteResult, u32, u32) {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    let mut sys_info = SYSTEM_INFO::default();
    unsafe {
        GetSystemInfo(&mut sys_info);
    }
    let logical_cores = sys_info.dwNumberOfProcessors.max(1);
    let page_size = sys_info.dwPageSize.max(4096);

    let mut rec = CheckRecorder::with_capacity(10);
    let mut physical_cores = 0u32;

    // 1. Dynamic host core / topology discovery
    rec.record(
        "cpu_topology_discovery",
        "GetSystemInfo + GetLogicalProcessorInformationEx",
        || {
            let get_topo = resolve_get_logical_processor_info_ex()
                .ok_or_else(|| "GetLogicalProcessorInformationEx unavailable".to_string())?;
            let mut needed = 0u32;
            let first = unsafe { get_topo(0, ptr::null_mut(), &mut needed) };
            let err = unsafe { GetLastError() };
            if first != 0 || err != ERROR_INSUFFICIENT_BUFFER || needed == 0 {
                return Err(format!(
                    "Topology probe failed: ret={first}, err={err}, len={needed}"
                ));
            }
            let mut buf = vec![0u8; needed as usize];
            let ok = unsafe { get_topo(0, buf.as_mut_ptr() as *mut c_void, &mut needed) };
            if ok == 0 {
                return Err(format!("GetLogicalProcessorInformationEx failed: {}", unsafe {
                    GetLastError()
                }));
            }
            let mut off = 0usize;
            let mut core_count = 0u32;
            while off + 8 <= needed as usize {
                let rel = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
                let size = u32::from_le_bytes(buf[off + 4..off + 8].try_into().unwrap()) as usize;
                if size < 8 || off + size > needed as usize {
                    break;
                }
                if rel == 0 {
                    core_count += 1;
                }
                off += size;
            }
            physical_cores = core_count.max(1);
            Ok(format!(
                "{logical_cores} logical / {physical_cores} physical cores, page={page_size}B, gran={}B",
                sys_info.dwAllocationGranularity
            ))
        },
    );

    // 2. 2x-core oversubscription torture
    let oversub_threads = if torture {
        (logical_cores * 3).clamp(8, 72) as usize
    } else {
        (logical_cores * 2).clamp(8, 48) as usize
    };
    rec.record(
        "oversubscription_2x_torture",
        "2x-Core Oversubscription Scheduler Torture",
        || {
            let tasks_per_thread = if torture { 400u64 } else { 150u64 };
            let total_tasks = (oversub_threads as u64) * tasks_per_thread;
            let next_task = AtomicU64::new(0);
            let accum = AtomicU64::new(0);

            thread::scope(|s| {
                for _ in 0..oversub_threads {
                    let nt = &next_task;
                    let ac = &accum;
                    s.spawn(move || {
                        let mut local = 0u64;
                        loop {
                            let id = nt.fetch_add(1, Ordering::Relaxed);
                            if id >= total_tasks {
                                break;
                            }
                            // Mix small compute + periodic OS yield under oversubscription
                            let v = id.wrapping_add(1);
                            local = local.wrapping_add(v);
                            if (id & 31) == 0 {
                                unsafe { SwitchToThread() };
                            }
                        }
                        ac.fetch_add(local, Ordering::Relaxed);
                    });
                }
            });

            let expected = total_tasks * (total_tasks + 1) / 2;
            let got = accum.load(Ordering::SeqCst);
            if got == expected {
                Ok(format!(
                    "{oversub_threads} threads ({}x cores), {total_tasks} tasks, 0 starvation",
                    oversub_threads / (logical_cores as usize).max(1)
                ))
            } else {
                Err(format!(
                    "Oversubscription mismatch: got={got}, want={expected}"
                ))
            }
        },
    );

    // 3. SRWLock exclusive + shared reader/writer contention
    rec.record(
        "srwlock_rw_contention",
        "SRWLock Exclusive + Shared Reader Contention",
        || {
            let mut lock = SRWLOCK::default();
            unsafe { InitializeSRWLock(&mut lock) };
            let shared = SharedCounterPair {
                lock,
                data: UnsafeCell::new((0, !0)),
            };
            let writes = if torture { 12_000u64 } else { 4_000u64 };
            let writer_done = AtomicU32::new(0);
            let readers_ready = AtomicU32::new(0);
            let reader_checks = AtomicU64::new(0);
            let torn_reads = AtomicU32::new(0);

            thread::scope(|s| {
                let sh = &shared;
                let wd = &writer_done;
                let rr = &readers_ready;
                s.spawn(move || {
                    while rr.load(Ordering::Acquire) < 4 {
                        std::hint::spin_loop();
                    }
                    for seq in 1..=writes {
                        unsafe {
                            let lp = &raw const sh.lock as *mut SRWLOCK;
                            AcquireSRWLockExclusive(lp);
                            (*sh.data.get()).0 = seq;
                            (*sh.data.get()).1 = !seq;
                            ReleaseSRWLockExclusive(lp);
                        }
                    }
                    wd.store(1, Ordering::Release);
                });

                for _ in 0..4 {
                    let sh = &shared;
                    let wd = &writer_done;
                    let rr = &readers_ready;
                    let rc = &reader_checks;
                    let tr = &torn_reads;
                    s.spawn(move || {
                        rr.fetch_add(1, Ordering::AcqRel);
                        let mut iters = 0u32;
                        while wd.load(Ordering::Acquire) == 0 || iters < 200 {
                            unsafe {
                                let lp = &raw const sh.lock as *mut SRWLOCK;
                                AcquireSRWLockShared(lp);
                                let (a, b) = *sh.data.get();
                                ReleaseSRWLockShared(lp);
                                if a != !b {
                                    tr.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            rc.fetch_add(1, Ordering::Relaxed);
                            iters += 1;
                        }
                    });
                }
            });

            let torn = torn_reads.load(Ordering::SeqCst);
            let reads = reader_checks.load(Ordering::SeqCst);
            if torn == 0 && reads > 0 {
                Ok(format!(
                    "{writes} exclusive writes, {reads} shared reads, 0 torn"
                ))
            } else {
                Err(format!("SRWLock RW failure: torn={torn}, reads={reads}"))
            }
        },
    );

    // 4. ConditionVariable WakeOne vs WakeAll thundering herd
    let mut srw_items_handoff = 0u64;
    rec.record(
        "condvar_wake_one_vs_wake_all",
        "ConditionVariable WakeOne + WakeAll Thundering Herd",
        || {
            // Part A: WakeConditionVariable MPMC ring
            let ring = BoundedRing::new();
            let producers = 4usize;
            let consumers = 4usize;
            let items_per = if torture { 400usize } else { 180usize };
            let total_items = (producers * items_per) as u64;
            let expected_sum = total_items * (total_items + 1) / 2;
            let got_sum = AtomicU64::new(0);
            let got_cnt = AtomicU64::new(0);

            thread::scope(|s| {
                for p in 0..producers {
                    let r = &ring;
                    s.spawn(move || {
                        for i in 0..items_per {
                            let val = (p * items_per + i + 1) as u64;
                            unsafe {
                                let lp = &raw const r.lock as *mut SRWLOCK;
                                let nf = &raw const r.not_full as *mut CONDITION_VARIABLE;
                                let ne = &raw const r.not_empty as *mut CONDITION_VARIABLE;
                                AcquireSRWLockExclusive(lp);
                                loop {
                                    let st = &mut *r.state.get();
                                    if st.count < st.buf.len() {
                                        let t = st.tail;
                                        st.buf[t] = val;
                                        st.tail = (t + 1) % st.buf.len();
                                        st.count += 1;
                                        break;
                                    }
                                    SleepConditionVariableSRW(nf, lp, INFINITE, 0);
                                }
                                WakeConditionVariable(ne);
                                ReleaseSRWLockExclusive(lp);
                            }
                        }
                    });
                }
                for _ in 0..consumers {
                    let r = &ring;
                    let gs = &got_sum;
                    let gc = &got_cnt;
                    s.spawn(move || {
                        loop {
                            let item = unsafe {
                                let lp = &raw const r.lock as *mut SRWLOCK;
                                let nf = &raw const r.not_full as *mut CONDITION_VARIABLE;
                                let ne = &raw const r.not_empty as *mut CONDITION_VARIABLE;
                                AcquireSRWLockExclusive(lp);
                                let v = loop {
                                    let st = &mut *r.state.get();
                                    if st.count > 0 {
                                        let it = st.buf[st.head];
                                        st.head = (st.head + 1) % st.buf.len();
                                        st.count -= 1;
                                        break Some(it);
                                    }
                                    if st.done {
                                        break None;
                                    }
                                    SleepConditionVariableSRW(ne, lp, INFINITE, 0);
                                };
                                if let Some(it) = v {
                                    WakeConditionVariable(nf);
                                    ReleaseSRWLockExclusive(lp);
                                    it
                                } else {
                                    ReleaseSRWLockExclusive(lp);
                                    break;
                                }
                            };
                            gs.fetch_add(item, Ordering::Relaxed);
                            if gc.fetch_add(1, Ordering::AcqRel) + 1 == total_items {
                                unsafe {
                                    let lp = &raw const r.lock as *mut SRWLOCK;
                                    let ne = &raw const r.not_empty as *mut CONDITION_VARIABLE;
                                    AcquireSRWLockExclusive(lp);
                                    (*r.state.get()).done = true;
                                    WakeAllConditionVariable(ne);
                                    ReleaseSRWLockExclusive(lp);
                                }
                            }
                        }
                    });
                }
            });
            srw_items_handoff = got_cnt.load(Ordering::SeqCst);
            if srw_items_handoff != total_items || got_sum.load(Ordering::SeqCst) != expected_sum {
                return Err("WakeOne ring sum mismatch".to_string());
            }

            // Part B: WakeAllConditionVariable thundering-herd epoch barrier
            struct Gate {
                lock: SRWLOCK,
                cv: CONDITION_VARIABLE,
                epoch: UnsafeCell<u32>,
            }
            unsafe impl Send for Gate {}
            unsafe impl Sync for Gate {}
            let mut gate = Gate {
                lock: SRWLOCK::default(),
                cv: CONDITION_VARIABLE::default(),
                epoch: UnsafeCell::new(0),
            };
            unsafe {
                InitializeSRWLock(&mut gate.lock);
                InitializeConditionVariable(&mut gate.cv);
            }
            let herd = 12usize;
            let epochs = if torture { 16u32 } else { 8u32 };
            let ready = AtomicU32::new(0);
            let woken = AtomicU32::new(0);
            thread::scope(|s| {
                for _ in 0..herd {
                    let g = &gate;
                    let rdy = &ready;
                    let wk = &woken;
                    s.spawn(move || {
                        let mut seen = 0u32;
                        while seen < epochs {
                            unsafe {
                                let lp = &raw const g.lock as *mut SRWLOCK;
                                let cv = &raw const g.cv as *mut CONDITION_VARIABLE;
                                AcquireSRWLockExclusive(lp);
                                rdy.fetch_add(1, Ordering::AcqRel);
                                while *g.epoch.get() == seen {
                                    SleepConditionVariableSRW(cv, lp, INFINITE, 0);
                                }
                                seen = *g.epoch.get();
                                ReleaseSRWLockExclusive(lp);
                            }
                            wk.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                }
                for ep in 1..=epochs {
                    while ready.load(Ordering::Acquire) < (ep * herd as u32) {
                        std::hint::spin_loop();
                    }
                    unsafe {
                        let lp = &raw const gate.lock as *mut SRWLOCK;
                        let cv = &raw const gate.cv as *mut CONDITION_VARIABLE;
                        AcquireSRWLockExclusive(lp);
                        *gate.epoch.get() = ep;
                        WakeAllConditionVariable(cv);
                        ReleaseSRWLockExclusive(lp);
                    }
                }
            });
            let total_herd_wakes = woken.load(Ordering::SeqCst);
            if total_herd_wakes != epochs * herd as u32 {
                return Err(format!("WakeAll lost wakes: {total_herd_wakes}"));
            }
            Ok(format!(
                "WakeOne={total_items} items, WakeAll={total_herd_wakes} herd wakeups"
            ))
        },
    );

    // 5. WaitOnAddress + WakeByAddressSingle/All + timeout check
    let mut woa_handoffs = 0u32;
    rec.record(
        "wait_on_address_stress",
        "WaitOnAddress Single/All & Timeout Stress",
        || {
            let woa = WaitOnAddressFns::load()
                .ok_or_else(|| "WaitOnAddress symbols unavailable".to_string())?;
            // Timeout test on unchanged value
            let stagnant = AtomicU32::new(42);
            let mut cmp_val = 42u32;
            let t_ok = unsafe {
                (woa.wait)(
                    &stagnant as *const AtomicU32 as *const c_void,
                    &mut cmp_val as *mut u32 as *const c_void,
                    4,
                    5,
                )
            };
            let t_err = unsafe { GetLastError() };
            if t_ok != 0 || t_err != ERROR_TIMEOUT {
                return Err(format!(
                    "WaitOnAddress timeout check failed: ret={t_ok}, err={t_err}"
                ));
            }

            // WakeByAddressAll + WakeByAddressSingle baton stress
            let woa_threads = 8u32;
            let rounds = if torture { 48u32 } else { 20u32 };
            let state = AtomicU32::new(0);
            let turns = AtomicU32::new(0);
            thread::scope(|s| {
                for id in 0..woa_threads {
                    let st = &state;
                    let tr = &turns;
                    let w = &woa;
                    s.spawn(move || {
                        for r in 0..rounds {
                            let target = r * woa_threads + id;
                            loop {
                                let cur = st.load(Ordering::Acquire);
                                if cur == target {
                                    break;
                                }
                                let mut obs = cur;
                                unsafe {
                                    (w.wait)(
                                        st as *const AtomicU32 as *const c_void,
                                        &mut obs as *mut u32 as *const c_void,
                                        4,
                                        2000,
                                    );
                                }
                            }
                            tr.fetch_add(1, Ordering::Relaxed);
                            st.store(target + 1, Ordering::Release);
                            unsafe {
                                if (r & 1) == 0 {
                                    (w.wake_all)(st as *const AtomicU32 as *const c_void);
                                } else {
                                    (w.wake_single)(st as *const AtomicU32 as *const c_void);
                                    (w.wake_all)(st as *const AtomicU32 as *const c_void);
                                }
                            }
                        }
                    });
                }
            });
            woa_handoffs = turns.load(Ordering::SeqCst);
            let expected = rounds * woa_threads;
            if woa_handoffs != expected {
                return Err(format!("WaitOnAddress handoffs {woa_handoffs}/{expected}"));
            }
            Ok(format!(
                "{woa_handoffs} baton handoffs, timeout=ERROR_TIMEOUT({t_err})"
            ))
        },
    );

    // 6. WaitForMultipleObjects (bWaitAll=FALSE vs TRUE, 0ms poll, short timeout)
    rec.record(
        "wait_for_multiple_objects",
        "WaitForMultipleObjects All/Any & Timeouts",
        || {
            let mut events = [ptr::null_mut(); 4];
            for slot in &mut events {
                let h = unsafe { CreateEventW(ptr::null_mut(), 1, 0, ptr::null()) };
                if h.is_null() {
                    return Err("CreateEventW failed".to_string());
                }
                *slot = h;
            }
            let _guards = [
                HandleGuard(events[0]),
                HandleGuard(events[1]),
                HandleGuard(events[2]),
                HandleGuard(events[3]),
            ];

            let poll = unsafe { WaitForMultipleObjects(4, events.as_ptr(), 0, 0) };
            let short_t = unsafe { WaitForMultipleObjects(4, events.as_ptr(), 0, 10) };
            if poll != WAIT_TIMEOUT || short_t != WAIT_TIMEOUT {
                return Err(format!(
                    "Expected WAIT_TIMEOUT: poll=0x{poll:x}, short=0x{short_t:x}"
                ));
            }

            unsafe { SetEvent(events[2]) };
            let any_res = unsafe { WaitForMultipleObjects(4, events.as_ptr(), 0, 500) };
            if any_res != WAIT_OBJECT_0 + 2 {
                return Err(format!("bWaitAll=FALSE expected +2, got 0x{any_res:x}"));
            }

            unsafe { ResetEvent(events[2]) };
            let ev_ptr_usize: [usize; 4] = events.map(|h| h as usize);
            let all_res = thread::scope(|s| {
                s.spawn(move || unsafe {
                    for raw in ev_ptr_usize {
                        SetEvent(raw as HANDLE);
                    }
                });
                unsafe { WaitForMultipleObjects(4, events.as_ptr(), 1, 2000) }
            });
            if all_res != WAIT_OBJECT_0 {
                return Err(format!("bWaitAll=TRUE failed: 0x{all_res:x}"));
            }
            Ok("poll=TIMEOUT, short=TIMEOUT, WaitAny=slot[2], WaitAll=OK".to_string())
        },
    );

    // 7. CreateSemaphoreW / ReleaseSemaphore bounded ring
    rec.record(
        "semaphore_bounded_ring",
        "CreateSemaphoreW / ReleaseSemaphore Bounded Ring",
        || {
            const CAP: usize = 8;
            let empty_sem = HandleGuard(unsafe {
                CreateSemaphoreW(ptr::null_mut(), CAP as i32, CAP as i32, ptr::null())
            });
            let full_sem = HandleGuard(unsafe {
                CreateSemaphoreW(ptr::null_mut(), 0, CAP as i32, ptr::null())
            });
            if empty_sem.0.is_null() || full_sem.0.is_null() {
                return Err("CreateSemaphoreW failed".to_string());
            }
            // Overflow release on full-capacity semaphore must fail with ERROR_TOO_MANY_POSTS
            let over = unsafe { ReleaseSemaphore(empty_sem.0, 1, ptr::null_mut()) };
            let over_err = unsafe { GetLastError() };
            if over != 0 || over_err != ERROR_TOO_MANY_POSTS {
                return Err(format!(
                    "Semaphore overflow check unexpected: ret={over}, err={over_err}"
                ));
            }

            let mut buf = [0u64; CAP];
            let mut lock = SRWLOCK::default();
            unsafe { InitializeSRWLock(&mut lock) };
            let mut head = 0usize;
            let mut tail = 0usize;
            let total = if torture { 1600u64 } else { 600u64 };
            let sum_out = AtomicU64::new(0);

            let emp_raw = empty_sem.0 as usize;
            let full_raw = full_sem.0 as usize;
            thread::scope(|s| {
                let lock_addr = &raw mut lock as usize;
                let buf_addr = &raw mut buf as usize;
                let tail_addr = &raw mut tail as usize;
                let head_addr = &raw mut head as usize;
                let so = &sum_out;

                s.spawn(move || {
                    for val in 1..=total {
                        unsafe {
                            WaitForSingleObject(emp_raw as HANDLE, INFINITE);
                            let lp = lock_addr as *mut SRWLOCK;
                            AcquireSRWLockExclusive(lp);
                            let t = *(tail_addr as *mut usize);
                            (*(buf_addr as *mut [u64; CAP]))[t] = val;
                            *(tail_addr as *mut usize) = (t + 1) % CAP;
                            ReleaseSRWLockExclusive(lp);
                            ReleaseSemaphore(full_raw as HANDLE, 1, ptr::null_mut());
                        }
                    }
                });
                s.spawn(move || {
                    for _ in 0..total {
                        let v = unsafe {
                            WaitForSingleObject(full_raw as HANDLE, INFINITE);
                            let lp = lock_addr as *mut SRWLOCK;
                            AcquireSRWLockExclusive(lp);
                            let h = *(head_addr as *mut usize);
                            let val = (*(buf_addr as *mut [u64; CAP]))[h];
                            *(head_addr as *mut usize) = (h + 1) % CAP;
                            ReleaseSRWLockExclusive(lp);
                            ReleaseSemaphore(emp_raw as HANDLE, 1, ptr::null_mut());
                            val
                        };
                        so.fetch_add(v, Ordering::Relaxed);
                    }
                });
            });

            let expected = total * (total + 1) / 2;
            let got = sum_out.load(Ordering::SeqCst);
            if got != expected {
                return Err(format!("Semaphore ring sum mismatch: {got}/{expected}"));
            }
            Ok(format!(
                "{total} items via Win32 semaphores, overflow rejected"
            ))
        },
    );

    // 8. QueryPerformanceCounter cross-thread monotonicity (16 threads, 0 backwards ticks)
    rec.record(
        "qpc_cross_thread_monotonicity",
        "QPC Cross-Thread Monotonicity (16 Threads)",
        || {
            let local_iters = if torture { 20_000usize } else { 5_000usize };
            let backwards = AtomicU32::new(0);
            let turn = AtomicU32::new(0);
            let prev_global = AtomicI64::new(clock.now_ticks());
            let handoff_rounds = if torture { 512u32 } else { 256u32 };

            thread::scope(|s| {
                for tid in 0..16u32 {
                    let bw = &backwards;
                    let tr = &turn;
                    let pg = &prev_global;
                    let clk = &clock;
                    s.spawn(move || {
                        let mut prev = clk.now_ticks();
                        for _ in 0..local_iters {
                            let cur = clk.now_ticks();
                            if cur < prev {
                                bw.fetch_add(1, Ordering::Relaxed);
                            }
                            prev = cur;
                        }
                        // Causal cross-thread handoff ordering
                        for r in 0..(handoff_rounds / 16) {
                            let ticket = r * 16 + tid;
                            while tr.load(Ordering::Acquire) != ticket {
                                std::hint::spin_loop();
                            }
                            let last = pg.load(Ordering::Acquire);
                            let now = clk.now_ticks();
                            if now < last {
                                bw.fetch_add(1, Ordering::Relaxed);
                            }
                            pg.store(now, Ordering::Release);
                            tr.store(ticket + 1, Ordering::Release);
                        }
                    });
                }
            });

            let bw_cnt = backwards.load(Ordering::SeqCst);
            if bw_cnt != 0 {
                return Err(format!("Detected {bw_cnt} backwards QPC ticks"));
            }
            Ok(format!(
                "16 threads x {local_iters} ticks + {handoff_rounds} causal handoffs, 0 backwards"
            ))
        },
    );

    // 9. CreateWaitableTimerExW high-res timer accuracy
    let mut high_res_timer = true;
    rec.record(
        "waitable_timer_high_res",
        "CreateWaitableTimerExW High-Res Accuracy",
        || {
            let mut timer = unsafe {
                CreateWaitableTimerExW(
                    ptr::null_mut(),
                    ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            if timer.is_null() {
                high_res_timer = false;
                timer = unsafe {
                    CreateWaitableTimerExW(ptr::null_mut(), ptr::null(), 0, TIMER_ALL_ACCESS)
                };
            }
            if timer.is_null() {
                return Err("CreateWaitableTimerExW failed".to_string());
            }
            let _tg = HandleGuard(timer);
            let mut total_ms = 0.0f64;
            for _ in 0..5 {
                let due_100ns: i64 = -20_000; // 2 ms
                let s = clock.now_ticks();
                let ok_set = unsafe {
                    SetWaitableTimer(timer, &due_100ns, 0, ptr::null(), ptr::null_mut(), 0)
                };
                let w = unsafe { WaitForSingleObject(timer, 2000) };
                let e = clock.now_ticks();
                if ok_set == 0 || w != WAIT_OBJECT_0 {
                    return Err(format!("WaitableTimer wait failed: set={ok_set}, w={w}"));
                }
                total_ms += clock.elapsed_ms(s, e);
            }
            let avg_ms = total_ms / 5.0;
            if avg_ms > 25.0 {
                return Err(format!(
                    "WaitableTimer excessive latency: avg={avg_ms:.2} ms"
                ));
            }
            Ok(format!(
                "5x2ms waits avg={avg_ms:.2} ms (high_res={high_res_timer})"
            ))
        },
    );

    // 10. TlsAlloc high-slot burst (64+ concurrent slots)
    rec.record(
        "tls_high_slot_burst",
        "TlsAlloc 64+ Concurrent Slot Burst & Free",
        || {
            let slot_count = if torture { 96usize } else { 64usize };
            let mut slots = Vec::with_capacity(slot_count);
            for _ in 0..slot_count {
                let s = unsafe { TlsAlloc() };
                if s == u32::MAX {
                    for f in slots {
                        unsafe { TlsFree(f) };
                    }
                    return Err("TlsAlloc burst exhausted".to_string());
                }
                slots.push(s);
            }
            let slots_ref = &slots;
            let workers_ok = thread::scope(|scope| {
                let mut hs = Vec::new();
                for tid in 0..4usize {
                    hs.push(scope.spawn(move || unsafe {
                        for (idx, &slot) in slots_ref.iter().enumerate() {
                            let tok = ((tid + 1) * 0x10000 + idx + 1) as *mut c_void;
                            if TlsSetValue(slot, tok) == 0 {
                                return false;
                            }
                        }
                        for (idx, &slot) in slots_ref.iter().enumerate() {
                            let tok = ((tid + 1) * 0x10000 + idx + 1) as *mut c_void;
                            if TlsGetValue(slot) != tok {
                                return false;
                            }
                        }
                        true
                    }));
                }
                hs.into_iter().all(|h| h.join().unwrap_or(false))
            });
            let mut freed = 0usize;
            for s in slots {
                if unsafe { TlsFree(s) } != 0 {
                    freed += 1;
                }
            }
            if workers_ok && freed == slot_count {
                Ok(format!(
                    "{slot_count} concurrent TLS slots x 4 threads freed cleanly"
                ))
            } else {
                Err(format!(
                    "TLS burst failed: workers_ok={workers_ok}, freed={freed}/{slot_count}"
                ))
            }
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();

    let mut details = JsonValue::object();
    details.push_field("logical_cores", JsonValue::from(logical_cores));
    details.push_field("physical_cores", JsonValue::from(physical_cores));
    details.push_field("oversubscription_threads", JsonValue::from(oversub_threads));
    details.push_field("srw_items_handoff", JsonValue::from(srw_items_handoff));
    details.push_field("wait_on_address_handoffs", JsonValue::from(woa_handoffs));
    details.push_field("high_res_waitable_timer", JsonValue::from(high_res_timer));

    let summary = if passed {
        format!(
            "{logical_cores} cores, {oversub_threads} workers ({}x), {}/{} checks OK",
            oversub_threads / (logical_cores as usize).max(1),
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    (
        SuiteResult {
            id: "02_cpu_threads_sync",
            name: "CPU Cores & Thread Synchronization",
            passed,
            duration_ms: elapsed_ms,
            summary,
            checks: rec.checks,
            details,
        },
        logical_cores,
        page_size,
    )
}
