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
    let console = match ipc::create_endpoint() {
        Ok(slot) => slot,
        Err(error) => {
            println!("[root] endpoint failed {:?}", error);
            return;
        }
    };
    let echo = match ipc::create_endpoint() {
        Ok(slot) => slot,
        Err(error) => {
            println!("[root] endpoint failed {:?}", error);
            return;
        }
    };
    if let Err(error) = ipc::mint(2, console, ipc::Rights::RECV) {
        println!("[root] console cap failed {:?}", error);
        return;
    }
    if let Err(error) = ipc::mint(3, echo, ipc::Rights::SEND.union(ipc::Rights::RECV)) {
        println!("[root] echo cap failed {:?}", error);
        return;
    }
    if let Err(error) = ipc::mint(4, console, ipc::Rights::SEND) {
        println!("[root] console send cap failed {:?}", error);
        return;
    }
    let Ok(console_cap) = ipc::read_cap(2) else {
        println!("[root] console cap missing");
        return;
    };
    task::spawn_with_caps(
        "console",
        task::Priority::Normal,
        console_server,
        vec![(0, console_cap)],
    );
    let Ok(echo_cap) = ipc::read_cap(3) else {
        println!("[root] echo cap missing");
        return;
    };
    task::spawn_with_caps(
        "echo",
        task::Priority::Normal,
        echo_server,
        vec![(0, echo_cap)],
    );
    let Ok(console_send) = ipc::read_cap(4) else {
        println!("[root] console send cap missing");
        return;
    };
    let Ok(echo_full) = ipc::read_cap(1) else {
        println!("[root] echo cap missing");
        return;
    };
    match user::spawn(
        "init",
        user::INIT_ELF,
        vec![(0, console_send), (1, echo_full)],
    ) {
        Ok(id) => println!("[root] init {} up", id),
        Err(error) => println!("[root] init failed {}", error),
    }
    let _ = ipc::delete(2);
    let _ = ipc::delete(3);
    let _ = ipc::delete(4);
    println!("[root] domains seeded");
}

pub fn console_server() {
    let mut line: Vec<u8> = Vec::new();
    loop {
        match ipc::recv(0) {
            Ok(message) => {
                let byte = message[0] as u8;
                if byte == 0 {
                    println!("[console] {}", core::str::from_utf8(&line).unwrap_or("?"));
                    line.clear();
                } else {
                    line.push(byte);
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
