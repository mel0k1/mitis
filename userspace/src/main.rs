#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const SYS_EXIT: u64 = 0;
const SYS_SEND: u64 = 1;
const SYS_RECV: u64 = 2;

const CONSOLE: u64 = 0;
const ECHO: u64 = 1;

const ROUNDS: u64 = 4;
const DELAY_SPINS: u64 = 10_000_000;

fn sys_send(slot: u64, message: [u64; 4]) -> u64 {
    let error;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_SEND => error,
            in("rdi") slot,
            in("rsi") message[0],
            in("rdx") message[1],
            in("rcx") message[2],
            in("r8") message[3],
        );
    }
    error
}

fn sys_recv(slot: u64) -> Result<[u64; 4], u64> {
    let error;
    let (m0, m1, m2, m3);
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_RECV => error,
            in("rdi") slot,
            lateout("rsi") m0,
            lateout("rdx") m1,
            lateout("rcx") m2,
            lateout("r8") m3,
        );
    }
    if error == 0 {
        Ok([m0, m1, m2, m3])
    } else {
        Err(error)
    }
}

fn sys_exit() -> ! {
    unsafe {
        asm!("int 0x80", in("rax") SYS_EXIT, options(noreturn));
    }
}

fn main() {
    for round in 1..=ROUNDS {
        if sys_send(ECHO, [round, 0, 0, 0]) != 0 {
            return;
        }
        let Ok(reply) = sys_recv(ECHO) else {
            return;
        };
        if reply[0] != round {
            return;
        }
        sys_send(CONSOLE, [b'0' as u64 + round, 0, 0, 0]);
        sys_send(CONSOLE, [0, 0, 0, 0]);
        delay(DELAY_SPINS);
    }
    for byte in b"userspace ok" {
        sys_send(CONSOLE, [*byte as u64, 0, 0, 0]);
    }
    sys_send(CONSOLE, [0, 0, 0, 0]);
    let _ = sys_recv(ECHO);
}

fn delay(count: u64) {
    let mut left = count;
    while left != 0 {
        core::hint::spin_loop();
        unsafe {
            core::ptr::write_volatile(&mut left, left - 1);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    main();
    sys_exit()
}

#[panic_handler]
fn on_panic(_: &PanicInfo) -> ! {
    sys_exit()
}
