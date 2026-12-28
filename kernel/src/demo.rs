use crate::arch::pci;
use crate::arch::pit;
use crate::println;
use crate::task;
use crate::task::ipc;
use crate::user;
use alloc::vec;
use alloc::vec::Vec;
use core::hint::spin_loop;

const ROUNDS: u64 = 3;
const PULSE_STEP_MS: u64 = 150;
const TICKER_STEP_MS: u64 = 400;
const MONITOR_AT_MS: u64 = 2000;
const CLIENT_ROUNDS: u64 = 6;
const CLIENT_STEP_MS: u64 = 700;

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
