use crate::arch::{cpu, gdt, idt};
use crate::boot;
use crate::println;
use crate::task;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use limine::mp::Cpu;

const MAX_APS: usize = 16;
const INCREMENTS: u64 = 250_000;

static AP_COUNT: AtomicU64 = AtomicU64::new(0);
static AP_UP: AtomicU64 = AtomicU64::new(0);
static AP_DONE: AtomicU64 = AtomicU64::new(0);
static JOBS_DONE: AtomicU64 = AtomicU64::new(0);
static COUNTER: AtomicU64 = AtomicU64::new(0);
static PER_AP: [AtomicU64; MAX_APS] = [const { AtomicU64::new(0) }; MAX_APS];
static BURNED: [AtomicBool; MAX_APS] = [const { AtomicBool::new(false) }; MAX_APS];
static START: AtomicBool = AtomicBool::new(false);
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

pub fn init() {
    let Some(response) = boot::smp_response() else {
        println!("[smp] no smp response, single cpu online");
        return;
    };
    let bsp = response.bsp_lapic_id();
    for cpu in response.cpus() {
        if cpu.lapic_id == bsp {
            continue;
        }
        if AP_COUNT.load(Ordering::Relaxed) >= MAX_APS as u64 {
            break;
        }
        let index = AP_COUNT.load(Ordering::Relaxed);
        cpu.extra.store(index, Ordering::Relaxed);
        AP_COUNT.fetch_add(1, Ordering::AcqRel);
        cpu.goto_address.write(ap_entry);
    }
    println!("[smp] {} aps woken", AP_COUNT.load(Ordering::Relaxed));
}

unsafe extern "C" fn ap_entry(cpu: &Cpu) -> ! {
    let index = cpu.extra.load(Ordering::Acquire) as usize;
    ap_main(index, cpu.lapic_id)
}

fn ap_main(index: usize, lapic: u32) -> ! {
    gdt::init();
    idt::init();
    AP_UP.fetch_add(1, Ordering::AcqRel);
    println!("[smp] ap {} up", lapic);
    loop {
        if START.load(Ordering::Acquire) && !BURNED[index].load(Ordering::Relaxed) {
            parallel_burn(index);
            BURNED[index].store(true, Ordering::Release);
            JOBS_DONE.fetch_add(1, Ordering::AcqRel);
            continue;
        }
        if SHUTDOWN.load(Ordering::Acquire) {
            break;
        }
        spin_loop();
    }
    AP_DONE.fetch_add(1, Ordering::AcqRel);
    println!("[smp] ap {} parked", lapic);
    cpu::halt()
}

pub fn ap_count() -> u64 {
    AP_COUNT.load(Ordering::Relaxed)
}

pub fn aps_up() -> u64 {
    AP_UP.load(Ordering::Relaxed)
}

pub fn aps_done() -> u64 {
    AP_DONE.load(Ordering::Relaxed)
}

pub fn jobs_done() -> u64 {
    JOBS_DONE.load(Ordering::Relaxed)
}

pub fn online_cpus() -> u64 {
    1 + AP_COUNT.load(Ordering::Relaxed)
}

pub fn counter() -> u64 {
    COUNTER.load(Ordering::Relaxed)
}

pub fn parallel_burn(index: usize) {
    for _ in 0..INCREMENTS {
        COUNTER.fetch_add(1, Ordering::Relaxed);
        PER_AP[index].fetch_add(1, Ordering::Relaxed);
        spin_loop();
    }
}

fn burned_count(aps: u64) -> u64 {
    BURNED
        .iter()
        .take(aps as usize)
        .filter(|slot| slot.load(Ordering::Relaxed))
        .count() as u64
}

fn per_ap_ok(aps: u64) -> bool {
    PER_AP
        .iter()
        .take(aps as usize)
        .all(|slot| slot.load(Ordering::Relaxed) == INCREMENTS)
}

pub fn begin_shutdown() {
    SHUTDOWN.store(true, Ordering::Release);
}

pub fn demo() {
    let aps = ap_count();
    if aps == 0 {
        println!("[smp] no aps, single cpu online");
        return;
    }
    while aps_up() < aps {
        task::yield_now();
    }
    println!("[smp] {} aps ready", aps_up());
    START.store(true, Ordering::Release);
    while burned_count(aps) < aps {
        task::yield_now();
    }
    println!("[smp] jobs {}/{} done", jobs_done(), aps);
    let counted = counter();
    let expected = aps * INCREMENTS;
    if counted == expected && per_ap_ok(aps) {
        println!("[smp] counter {} ok", counted);
        println!("[smp] per-ap counters ok");
    } else {
        println!("[smp] counter {} expected {} mismatch", counted, expected);
    }
    begin_shutdown();
    while aps_done() < aps {
        task::yield_now();
    }
    println!("[smp] online {} cpus", online_cpus());
    loop {
        task::yield_now();
    }
}
