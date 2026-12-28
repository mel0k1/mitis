use crate::arch::pci;
use crate::arch::pit;
use crate::memory::ivm;
use crate::println;
use crate::task;
use crate::task::ipc;
use crate::user;
use crate::xheap;
use alloc::vec;
use alloc::vec::Vec;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU64, Ordering};

const ROUNDS: u64 = 3;
const PULSE_STEP_MS: u64 = 150;
const TICKER_STEP_MS: u64 = 400;
const MONITOR_AT_MS: u64 = 2000;
const CLIENT_ROUNDS: u64 = 6;
const CLIENT_STEP_MS: u64 = 700;
const XROUNDS: u64 = 3;
const HOG_BEATS: u64 = 4;
pub const HOG_BUDGET_TICKS: u64 = 2;
pub const HOG_PERIOD_TICKS: u64 = 10;
const HOG_BURN_TICKS: u64 = 8;
const MCS_ROUNDS: u64 = 3;
const MCS_SERVE_MS: u64 = 30;
const SC_REPORT_AT_MS: u64 = 5200;
const VM_KERNEL_AT_MS: u64 = 1000;
const VM_ROUNDS: u64 = 12;

static VMK_DONE: AtomicU64 = AtomicU64::new(0);
static VMK_ARENA_WAITS: AtomicU64 = AtomicU64::new(0);

pub fn pulse() {
    run("pulse", PULSE_STEP_MS);
}

pub fn ticker_a() {
    run("t1", TICKER_STEP_MS);
}

pub fn ticker_b() {
    run("t2", TICKER_STEP_MS);
}

pub fn monitor() {
    while pit::uptime_ms() < MONITOR_AT_MS {
        task::yield_now();
    }
    let tasks = task::snapshot();
    println!("[tasks] {} alive", tasks.len());
    for info in tasks {
        println!(
            "id {} {} {} {} {} {} ms",
            info.id,
            info.name,
            task::Domain::name(info.domain),
            task::Priority::name(info.priority),
            task::State::name(info.state),
            info.cpu_ms
        );
        if info.sc_budget != u64::MAX {
            println!(
                "sc id {} {} left {} budget {} passive {} throttles {} refills {}",
                info.id,
                info.name,
                info.sc_left,
                info.sc_budget,
                info.passive,
                info.throttles,
                info.refills
            );
        }
    }
}

pub fn server() {
    let slot = match ipc::create_endpoint() {
        Ok(slot) => slot,
        Err(error) => {
            println!("[server] endpoint failed {:?}", error);
            return;
        }
    };
    for (slot, rights) in ipc::slots() {
        println!("[server] cap {} {}", slot, rights);
    }
    if let Err(error) = ipc::mint(1, slot, ipc::Rights::SEND) {
        println!("[server] mint failed {:?}", error);
        return;
    }
    match ipc::read_cap(1) {
        Ok(capability) => {
            println!("[server] client cap {}", capability.rights.describe());
            task::spawn_with_caps(
                "client",
                task::Priority::Normal,
                client,
                vec![(0, capability)],
            );
        }
        Err(error) => println!("[server] read cap failed {:?}", error),
    }
    let _ = ipc::delete(1);
    for _ in 1..=CLIENT_ROUNDS {
        match ipc::recv(slot) {
            Ok(message) => println!("[server] got {} from client", message[0]),
            Err(error) => {
                println!("[server] recv failed {:?}", error);
                return;
            }
        }
    }
    println!("[server] done");
}

pub fn client() {
    for (slot, rights) in ipc::slots() {
        println!("[client] cap {} {}", slot, rights);
    }
    match ipc::recv(0) {
        Err(ipc::IpcError::NoRights) => println!("[client] recv denied as expected"),
        Err(error) => println!("[client] recv wrong error {:?}", error),
        Ok(_) => println!("[client] recv unexpectedly allowed"),
    }
    match ipc::send(9, [0; 4]) {
        Err(ipc::IpcError::BadSlot) => println!("[client] alien slot denied as expected"),
        other => println!("[client] alien slot unexpected {:?}", other),
    }
    for round in 1..=CLIENT_ROUNDS {
        busy(CLIENT_STEP_MS);
        match ipc::send(0, [round, 0, 0, 0]) {
            Ok(()) => println!("[client] sent {}", round),
            Err(error) => {
                println!("[client] send failed {:?}", error);
                return;
            }
        }
    }
    println!("[client] done");
}

pub fn root() {
    let Ok(shell_in) = ipc::create_endpoint() else {
        println!("[root] endpoint failed");
        return;
    };
    let Ok(console) = ipc::create_endpoint() else {
        println!("[root] endpoint failed");
        return;
    };
    let Ok(echo) = ipc::create_endpoint() else {
        println!("[root] endpoint failed");
        return;
    };
    let Ok(ps2_irq) = ipc::create_endpoint() else {
        println!("[root] endpoint failed");
        return;
    };
    let Ok(ata_svc) = ipc::create_endpoint() else {
        println!("[root] endpoint failed");
        return;
    };
    let Ok(nvme_svc) = ipc::create_endpoint() else {
        println!("[root] endpoint failed");
        return;
    };
    if ipc::mint(11, console, ipc::Rights::RECV).is_err() {
        println!("[root] console cap failed");
        return;
    }
    if ipc::mint(12, echo, ipc::Rights::SEND.union(ipc::Rights::RECV)).is_err() {
        println!("[root] echo cap failed");
        return;
    }
    if ipc::mint(13, shell_in, ipc::Rights::RECV).is_err() {
        println!("[root] shell cap failed");
        return;
    }
    if ipc::mint(14, shell_in, ipc::Rights::SEND).is_err() {
        println!("[root] shell send cap failed");
        return;
    }
    if ipc::mint(15, ps2_irq, ipc::Rights::RECV).is_err() {
        println!("[root] ps2 irq cap failed");
        return;
    }
    if ipc::mint(16, console, ipc::Rights::SEND).is_err() {
        println!("[root] console send cap failed");
        return;
    }
    if ipc::mint(17, ata_svc, ipc::Rights::SEND.union(ipc::Rights::RECV)).is_err() {
        println!("[root] ata cap failed");
        return;
    }
    if ipc::mint(18, nvme_svc, ipc::Rights::SEND.union(ipc::Rights::RECV)).is_err() {
        println!("[root] nvme cap failed");
        return;
    }
    if ipc::mint(19, nvme_svc, ipc::Rights::SEND.union(ipc::Rights::RECV)).is_err() {
        println!("[root] blktest cap failed");
        return;
    }
    task::spawn_with_caps("shell", task::Priority::Normal, crate::shell::run, sole(13));
    task::spawn_with_caps("console", task::Priority::Normal, console_server, sole(11));
    task::spawn_with_caps("echo", task::Priority::Normal, echo_server, sole(12));
    let ps2_port = ipc::grant_ioport(0x60, 5);
    let ps2_line = ipc::grant_irq(1);
    let mut ps2_caps: Vec<(usize, ipc::Capability)> = Vec::new();
    if let Some(capability) = granted(ps2_port) {
        ps2_caps.push((0, capability));
    }
    if let Some(capability) = granted(ps2_line) {
        ps2_caps.push((1, capability));
    }
    if let Ok(capability) = ipc::read_cap(15) {
        ps2_caps.push((2, capability));
    }
    if let Ok(capability) = ipc::read_cap(14) {
        ps2_caps.push((3, capability));
    }
    if let Ok(capability) = ipc::read_cap(16) {
        ps2_caps.push((4, capability));
    }
    match user::spawn("ps2", user::PS2_ELF, ps2_caps) {
        Ok(id) => println!("[root] ps2 {} up", id),
        Err(error) => println!("[root] ps2 failed {}", error),
    }
    let ata_first = ipc::grant_ioport(0x1f0, 8);
    let ata_second = ipc::grant_ioport(0x3f4, 4);
    let mut ata_caps: Vec<(usize, ipc::Capability)> = Vec::new();
    if let Some(capability) = granted(ata_first) {
        ata_caps.push((0, capability));
    }
    if let Some(capability) = granted(ata_second) {
        ata_caps.push((1, capability));
    }
    if let Ok(capability) = ipc::read_cap(17) {
        ata_caps.push((2, capability));
    }
    if let Ok(capability) = ipc::read_cap(16) {
        ata_caps.push((3, capability));
    }
    match user::spawn("ata", user::ATA_ELF, ata_caps) {
        Ok(id) => println!("[root] ata {} up", id),
        Err(error) => println!("[root] ata failed {}", error),
    }
    let nvme_dev = pci::find(1, 8).and_then(|index| ipc::grant_device(index).ok());
    let mut nvme_caps: Vec<(usize, ipc::Capability)> = Vec::new();
    if let Some(capability) = nvme_dev.and_then(|slot| ipc::read_cap(slot).ok()) {
        nvme_caps.push((0, capability));
    }
    if let Ok(capability) = ipc::read_cap(18) {
        nvme_caps.push((1, capability));
    }
    if let Ok(capability) = ipc::read_cap(16) {
        nvme_caps.push((2, capability));
    }
    match user::spawn("nvme", user::NVME_ELF, nvme_caps) {
        Ok(id) => println!("[root] nvme {} up", id),
        Err(error) => println!("[root] nvme failed {}", error),
    }
    let mut blktest_caps: Vec<(usize, ipc::Capability)> = Vec::new();
    if let Ok(capability) = ipc::read_cap(19) {
        blktest_caps.push((0, capability));
    }
    if let Ok(capability) = ipc::read_cap(16) {
        blktest_caps.push((1, capability));
    }
    match user::spawn("blktest", user::BLKTEST_ELF, blktest_caps) {
        Ok(id) => println!("[root] blktest {} up", id),
        Err(error) => println!("[root] blktest failed {}", error),
    }
    let mut rebel_caps: Vec<(usize, ipc::Capability)> = Vec::new();
    if let Ok(capability) = ipc::read_cap(16) {
        rebel_caps.push((0, capability));
    }
    match user::spawn("rebel", user::REBEL_ELF, rebel_caps) {
        Ok(id) => println!("[root] rebel {} up", id),
        Err(error) => println!("[root] rebel failed {}", error),
    }
    let mut init_caps: Vec<(usize, ipc::Capability)> = Vec::new();
    if let Ok(capability) = ipc::read_cap(16) {
        init_caps.push((0, capability));
    }
    if let Ok(capability) = ipc::read_cap(echo) {
        init_caps.push((1, capability));
    }
    match user::spawn("init", user::INIT_ELF, init_caps) {
        Ok(id) => println!("[root] init {} up", id),
        Err(error) => println!("[root] init failed {}", error),
    }
    let mut vma_caps: Vec<(usize, ipc::Capability)> = Vec::new();
    if let Ok(capability) = ipc::read_cap(16) {
        vma_caps.push((0, capability));
    }
    match user::spawn("vma", user::VMA_ELF, vma_caps) {
        Ok(id) => println!("[root] vma {} up", id),
        Err(error) => println!("[root] vma failed {}", error),
    }
    let mut vmb_caps: Vec<(usize, ipc::Capability)> = Vec::new();
    if let Ok(capability) = ipc::read_cap(16) {
        vmb_caps.push((0, capability));
    }
    match user::spawn("vmb", user::VMB_ELF, vmb_caps) {
        Ok(id) => println!("[root] vmb {} up", id),
        Err(error) => println!("[root] vmb failed {}", error),
    }
    for slot in 11..=19 {
        let _ = ipc::delete(slot);
    }
    println!("[root] domains seeded");
}

fn sole(slot: usize) -> Vec<(usize, ipc::Capability)> {
    match ipc::read_cap(slot) {
        Ok(capability) => vec![(0, capability)],
        Err(_) => Vec::new(),
    }
}

fn granted(slot: Result<usize, ipc::IpcError>) -> Option<ipc::Capability> {
    ipc::read_cap(slot.ok()?).ok()
}

pub fn console_server() {
    let mut line: Vec<u8> = Vec::new();
    loop {
        match ipc::recv(0) {
            Ok(message) => {
                if message[0] == 0 && message[1] != 0 {
                    match xheap::RRef::from_delivered(message[1]) {
                        Some(rref) => {
                            let text = rref
                                .as_slice()
                                .and_then(|bytes| core::str::from_utf8(bytes).ok())
                                .unwrap_or("?");
                            println!("[console] xheap: {}", text);
                            drop(rref);
                        }
                        None => println!("[console] xheap handle rejected"),
                    }
                    continue;
                }
                let mut done = false;
                for word in message {
                    if done {
                        break;
                    }
                    for shift in (0..64).step_by(8) {
                        let byte = ((word >> shift) & 0xff) as u8;
                        if byte == 0 {
                            println!("[console] {}", core::str::from_utf8(&line).unwrap_or("?"));
                            line.clear();
                            done = true;
                            break;
                        }
                        line.push(byte);
                    }
                }
            }
            Err(error) => {
                println!("[console] recv failed {:?}", error);
                return;
            }
        }
    }
}

pub fn echo_server() {
    loop {
        match ipc::recv(0) {
            Ok(message) => {
                println!("[echo] round {}", message[0]);
                if let Err(error) = ipc::send(0, [message[0], 0, 0, 0]) {
                    println!("[echo] reply failed {:?}", error);
                    return;
                }
            }
            Err(error) => {
                println!("[echo] recv failed {:?}", error);
                return;
            }
        }
    }
}

pub fn idle() {
    loop {
        x86_64::instructions::interrupts::enable_and_hlt();
        task::yield_now();
    }
}

pub fn xprod() {
    let slot = match ipc::create_endpoint() {
        Ok(slot) => slot,
        Err(_) => return,
    };
    if ipc::mint(1, slot, ipc::Rights::SEND.union(ipc::Rights::RECV)).is_err() {
        return;
    }
    let Ok(capability) = ipc::read_cap(1) else {
        return;
    };
    task::spawn_with_caps(
        "xcons",
        task::Priority::Normal,
        xcons,
        vec![(0, capability)],
    );
    let _ = ipc::delete(1);
    for round in 1..=XROUNDS {
        let Some(mut rref) = xheap::RRef::new() else {
            return;
        };
        let text = alloc::format!("zero-copy {}", round);
        if !rref.write(text.as_bytes()) {
            return;
        }
        if ipc::send_rref(slot, rref, round).is_err() {
            return;
        }
    }
    println!("[xheap] zero-copy ok");
    loop {
        task::yield_now();
    }
}

pub fn xcons() {
    for round in 1..=XROUNDS {
        let Ok((_message, rref)) = ipc::recv_rref(0) else {
            println!("[xheap] handle rejected");
            return;
        };
        let ok = rref
            .as_slice()
            .map(|bytes| bytes == alloc::format!("zero-copy {}", round).as_bytes())
            .unwrap_or(false);
        drop(rref);
        if !ok {
            println!("[xheap] payload mismatch");
            return;
        }
        println!("[xheap] round {} verified", round);
    }
    loop {
        let _ = ipc::recv(0);
    }
}

pub fn hog() {
    let Some(id) = task::current_id() else {
        return;
    };
    for beat in 1..=HOG_BEATS {
        let start = task::ticks_of(id);
        loop {
            for _ in 0..2000 {
                spin_loop();
            }
            if task::ticks_of(id).saturating_sub(start) >= HOG_BURN_TICKS {
                break;
            }
        }
        println!("[hog] beat {} at {} ms", beat, pit::uptime_ms());
    }
    println!("[hog] done");
    loop {
        task::yield_now();
    }
}

pub fn mcs_server() {
    let slot = match ipc::create_endpoint() {
        Ok(slot) => slot,
        Err(_) => return,
    };
    if ipc::mint(1, slot, ipc::Rights::SEND.union(ipc::Rights::RECV)).is_err() {
        return;
    }
    let Ok(capability) = ipc::read_cap(1) else {
        return;
    };
    task::spawn_with_caps(
        "mcli",
        task::Priority::Normal,
        mcs_client,
        vec![(0, capability)],
    );
    let _ = ipc::delete(1);
    loop {
        let Ok(message) = ipc::recv(slot) else {
            return;
        };
        busy(MCS_SERVE_MS);
        println!("[mcs] passive serve {}", message[0]);
        if ipc::send(slot, [message[0], 0, 0, 0]).is_err() {
            return;
        }
    }
}

pub fn mcs_client() {
    for round in 1..=MCS_ROUNDS {
        busy(10);
        if ipc::send(0, [round, 0, 0, 0]).is_err() {
            return;
        }
        match ipc::recv(0) {
            Ok(reply) if reply[0] == round => {}
            _ => return,
        }
        println!("[mcs] client got {}", round);
    }
    println!("[mcs] client done");
    loop {
        let _ = ipc::recv(0);
    }
}

pub fn sc_report() {
    while pit::uptime_ms() < SC_REPORT_AT_MS {
        task::yield_now();
    }
    let tasks = task::snapshot();
    for info in &tasks {
        if info.name == "hog" {
            println!(
                "[mcs] hog cpu {} ms throttled {} refills {}",
                info.cpu_ms, info.throttles, info.refills
            );
        }
        if info.name == "msrv" {
            println!(
                "[mcs] passive cpu {} ms donated {} ticks",
                info.cpu_ms,
                task::donated_ticks()
            );
        }
    }
    loop {
        task::yield_now();
    }
}

pub fn vmk0() {
    vmk(0);
}

pub fn vmk1() {
    vmk(1);
}

fn vmk(which: u64) {
    while pit::uptime_ms() < VM_KERNEL_AT_MS + which * 60 {
        task::yield_now();
    }
    if which == 0 {
        VMK_ARENA_WAITS.store(ivm::stats().lock_waits, Ordering::Relaxed);
    }
    ivm::set_stress(4);
    for round in 0..VM_ROUNDS {
        let (lo_a, pages_a, lo_b, pages_b) = if round % 2 == 0 {
            (
                ivm::BALL_BASE,
                40u64,
                ivm::BALL_BASE + 24 * ivm::PAGE,
                40u64,
            )
        } else {
            (
                ivm::BALL_BASE + 8 * ivm::PAGE,
                40u64,
                ivm::BALL_BASE + 32 * ivm::PAGE,
                32u64,
            )
        };
        let (lo, pages) = if which == 0 {
            (lo_a, pages_a)
        } else {
            (lo_b, pages_b)
        };
        let _ = ivm::unmap(lo, pages);
        let _ = ivm::map_at(lo, pages, ivm::Kind::Anon);
    }
    VMK_DONE.fetch_add(1, Ordering::AcqRel);
    loop {
        task::yield_now();
    }
}

pub fn vmcheck() {
    while VMK_DONE.load(Ordering::Acquire) < 2 {
        task::yield_now();
    }
    ivm::set_stress(0);
    let stats = ivm::stats();
    println!(
        "[ivm] ops map {} unmap {} alloc {} query {}",
        stats.map_ops, stats.unmap_ops, stats.alloc_ops, stats.query_ops
    );
    println!(
        "[ivm] overlap waits {} restarts {} retries {}",
        stats
            .lock_waits
            .saturating_sub(VMK_ARENA_WAITS.load(Ordering::Relaxed)),
        stats.lock_restarts,
        stats.claim_retries
    );
    println!(
        "[ivm] arena waits {}",
        VMK_ARENA_WAITS.load(Ordering::Relaxed)
    );
    println!(
        "[ivm] arenas hits {} misses {}",
        stats.arena_hits, stats.arena_misses
    );
    println!(
        "[ivm] pages mapped {} freed {}",
        stats.pages_mapped, stats.pages_freed
    );
    match ivm::validate() {
        Ok(report) => {
            println!("[ivm] nodes {} validate ok", report.nodes);
            println!(
                "[ivm] ball covered {}/{}",
                report.ball_pages,
                ivm::BALL_PAGES
            );
        }
        Err(what) => println!("[ivm] validate FAILED {}", what),
    }
    loop {
        task::yield_now();
    }
}

fn run(name: &'static str, step_ms: u64) {
    for round in 1..=ROUNDS {
        busy(step_ms);
        println!("[{name}] {round}");
    }
    println!("[{name}] done");
}

fn busy(step_ms: u64) {
    let start = pit::uptime_ms();
    while pit::uptime_ms().saturating_sub(start) < step_ms {
        spin_loop();
    }
}
