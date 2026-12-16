//! Suite 02: Live core discovery, high-contention SRWLock + ConditionVariable, WaitOnAddress, and CreateWaitableTimerExW.

use super::ffi::{
    AcquireSRWLockExclusive, AcquireSRWLockShared, CONDITION_VARIABLE,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CloseHandle, CreateWaitableTimerExW, GetSystemInfo,
    INFINITE, InitializeConditionVariable, InitializeSRWLock, QpcClock, ReleaseSRWLockExclusive,
    ReleaseSRWLockShared, SRWLOCK, SYSTEM_INFO, SetWaitableTimer, SleepConditionVariableSRW,
    TIMER_ALL_ACCESS, WAIT_OBJECT_0, WaitForSingleObject, WaitOnAddressFns,
    WakeAllConditionVariable, WakeConditionVariable,
};
use crate::json::JsonValue;
use crate::platform::SuiteResult;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::thread;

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

pub fn run_suite() -> (SuiteResult, u32, u32) {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    let mut sys_info = SYSTEM_INFO::default();
    unsafe {
        GetSystemInfo(&mut sys_info);
    }
    let logical_cores = sys_info.dwNumberOfProcessors.max(1);
    let page_size = sys_info.dwPageSize.max(4096);
    let workers = logical_cores.clamp(2, 16) as usize;

    let mut errors = Vec::new();

    // 1. High-contention SRWLock + ConditionVariable bounded ring handoff + shared-reader burst
    let ring = BoundedRing::new();
    let items_per_producer = 400usize;
    let producers = (workers / 2).max(1);
    let consumers = (workers - producers).max(1);
    let total_items = (producers * items_per_producer) as u64;
    let expected_sum = total_items * (total_items + 1) / 2;
    let consumed_sum = AtomicU64::new(0);
    let consumed_count = AtomicU64::new(0);
    let shared_reads = AtomicU64::new(0);

    thread::scope(|scope| {
        for p in 0..producers {
            let ring_ref = &ring;
            scope.spawn(move || {
                for i in 0..items_per_producer {
                    let val = (p * items_per_producer + i + 1) as u64;
                    unsafe {
                        let lock_ptr = &raw const ring_ref.lock as *mut SRWLOCK;
                        let nf_ptr = &raw const ring_ref.not_full as *mut CONDITION_VARIABLE;
                        let ne_ptr = &raw const ring_ref.not_empty as *mut CONDITION_VARIABLE;
                        AcquireSRWLockExclusive(lock_ptr);
                        loop {
                            let st = &mut *ring_ref.state.get();
                            if st.count < st.buf.len() {
                                let tail = st.tail;
                                st.buf[tail] = val;
                                st.tail = (tail + 1) % st.buf.len();
                                st.count += 1;
                                break;
                            }
                            SleepConditionVariableSRW(nf_ptr, lock_ptr, INFINITE, 0);
                        }
                        WakeConditionVariable(ne_ptr);
                        ReleaseSRWLockExclusive(lock_ptr);
                    }
                }
            });
        }

        for _ in 0..consumers {
            let ring_ref = &ring;
            let sum_ref = &consumed_sum;
            let cnt_ref = &consumed_count;
            let sr_ref = &shared_reads;
            scope.spawn(move || {
                loop {
                    let item = unsafe {
                        let lock_ptr = &raw const ring_ref.lock as *mut SRWLOCK;
                        let nf_ptr = &raw const ring_ref.not_full as *mut CONDITION_VARIABLE;
                        let ne_ptr = &raw const ring_ref.not_empty as *mut CONDITION_VARIABLE;
                        AcquireSRWLockExclusive(lock_ptr);
                        let v = loop {
                            let st = &mut *ring_ref.state.get();
                            if st.count > 0 {
                                let item = st.buf[st.head];
                                st.head = (st.head + 1) % st.buf.len();
                                st.count -= 1;
                                break Some(item);
                            }
                            if st.done {
                                break None;
                            }
                            SleepConditionVariableSRW(ne_ptr, lock_ptr, INFINITE, 0);
                        };
                        let val = if let Some(item) = v {
                            WakeConditionVariable(nf_ptr);
                            ReleaseSRWLockExclusive(lock_ptr);
                            item
                        } else {
                            ReleaseSRWLockExclusive(lock_ptr);
                            break;
                        };

                        // Periodic shared lock acquisition test
                        if (val & 15) == 0 {
                            AcquireSRWLockShared(lock_ptr);
                            sr_ref.fetch_add(1, Ordering::Relaxed);
                            ReleaseSRWLockShared(lock_ptr);
                        }
                        val
                    };
                    sum_ref.fetch_add(item, Ordering::Relaxed);
                    let done_now = cnt_ref.fetch_add(1, Ordering::AcqRel) + 1;
                    if done_now == total_items {
                        unsafe {
                            let lock_ptr = &raw const ring_ref.lock as *mut SRWLOCK;
                            let ne_ptr = &raw const ring_ref.not_empty as *mut CONDITION_VARIABLE;
                            AcquireSRWLockExclusive(lock_ptr);
                            (*ring_ref.state.get()).done = true;
                            WakeAllConditionVariable(ne_ptr);
                            ReleaseSRWLockExclusive(lock_ptr);
                        }
                    }
                }
            });
        }
    });

    let got_sum = consumed_sum.load(Ordering::SeqCst);
    let got_cnt = consumed_count.load(Ordering::SeqCst);
    if got_cnt != total_items || got_sum != expected_sum {
        errors.push(format!(
            "SRWLock ring mismatch: count {got_cnt}/{total_items}, sum {got_sum}/{expected_sum}"
        ));
    }

    // 2. WaitOnAddress / WakeByAddressAll multi-thread baton handoffs
    let rounds = 192u32;
    let baton_turns = AtomicU32::new(0);
    let mut woa_lost = 0u32;
    if let Some(woa) = WaitOnAddressFns::load() {
        let state = AtomicU32::new(0);
        let woa_ref = &woa;
        let state_ref = &state;
        let turns_ref = &baton_turns;
        thread::scope(|scope| {
            for id in 0..workers as u32 {
                scope.spawn(move || {
                    for round in 0..rounds {
                        let target = round * (workers as u32) + id;
                        loop {
                            let cur = state_ref.load(Ordering::Acquire);
                            if cur == target {
                                break;
                            }
                            let mut observed = cur;
                            let ok = unsafe {
                                (woa_ref.wait)(
                                    state_ref as *const AtomicU32 as *const c_void,
                                    &mut observed as *mut u32 as *const c_void,
                                    4,
                                    3000,
                                )
                            };
                            if ok == 0 && state_ref.load(Ordering::Acquire) != target {
                                break;
                            }
                        }
                        if state_ref.load(Ordering::Acquire) == target {
                            turns_ref.fetch_add(1, Ordering::Relaxed);
                            state_ref.store(target + 1, Ordering::Release);
                            unsafe {
                                (woa_ref.wake_all)(state_ref as *const AtomicU32 as *const c_void);
                            }
                        }
                    }
                });
            }
        });
        let expected_turns = rounds * workers as u32;
        if baton_turns.load(Ordering::SeqCst) != expected_turns {
            woa_lost = expected_turns.saturating_sub(baton_turns.load(Ordering::SeqCst));
            errors.push(format!("WaitOnAddress lost {woa_lost} handoffs"));
        }
    } else {
        errors.push("WaitOnAddress symbols unavailable".to_string());
    }

    // 3. CreateWaitableTimerExW timed waits (5 x 2 ms)
    let mut timer = unsafe {
        CreateWaitableTimerExW(
            ptr::null_mut(),
            ptr::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        )
    };
    let mut high_res_timer = true;
    if timer.is_null() {
        high_res_timer = false;
        timer =
            unsafe { CreateWaitableTimerExW(ptr::null_mut(), ptr::null(), 0, TIMER_ALL_ACCESS) };
    }
    let mut timer_waits_ok = 0u32;
    if !timer.is_null() {
        for _ in 0..5 {
            let due_100ns: i64 = -20_000; // 2 ms relative
            if unsafe { SetWaitableTimer(timer, &due_100ns, 0, ptr::null(), ptr::null_mut(), 0) }
                != 0
                && unsafe { WaitForSingleObject(timer, 2000) } == WAIT_OBJECT_0
            {
                timer_waits_ok += 1;
            }
        }
        unsafe { CloseHandle(timer) };
    }
    if timer_waits_ok != 5 {
        errors.push(format!(
            "CreateWaitableTimerExW completed {timer_waits_ok}/5"
        ));
    }

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = errors.is_empty();

    let mut details = JsonValue::object();
    details.push_field("logical_cores", JsonValue::from(logical_cores));
    details.push_field("worker_threads", JsonValue::from(workers));
    details.push_field("srw_items_handoff", JsonValue::from(got_cnt));
    details.push_field(
        "srw_shared_bursts",
        JsonValue::from(shared_reads.load(Ordering::Relaxed)),
    );
    details.push_field(
        "wait_on_address_handoffs",
        JsonValue::from(baton_turns.load(Ordering::Relaxed)),
    );
    details.push_field("lost_wakeups", JsonValue::from(woa_lost));
    details.push_field("high_res_waitable_timer", JsonValue::from(high_res_timer));
    details.push_field("timer_waits_ok", JsonValue::from(timer_waits_ok));
    if !errors.is_empty() {
        details.push_field("errors", JsonValue::from(errors.join("; ")));
    }

    let summary = if passed {
        format!(
            "{logical_cores} cores -> {workers} workers, {got_cnt} SRW + {} WoA handoffs, 0 lost",
            baton_turns.load(Ordering::Relaxed)
        )
    } else {
        errors.join("; ")
    };

    (
        SuiteResult {
            id: "02_cpu_threads_sync",
            name: "CPU Cores & Thread Synchronization",
            passed,
            duration_ms: elapsed_ms,
            summary,
            details,
        },
        logical_cores,
        page_size,
    )
}
