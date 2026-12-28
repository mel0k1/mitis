#![no_std]
#![no_main]

use core::panic::PanicInfo;
use userspace::{console_line, sys_exit, sys_recv, sys_send};

const CONSOLE: u64 = 0;
const ECHO: u64 = 1;

const ROUNDS: u64 = 4;
const DELAY_SPINS: u64 = 10_000_000;

fn delay(count: u64) {
    let mut left = count;
    while left != 0 {
        core::hint::spin_loop();
        unsafe {
            core::ptr::write_volatile(&mut left, left - 1);
        }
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
        let digit = [b'0' + round as u8];
        console_line(CONSOLE, core::str::from_utf8(&digit).unwrap_or("?"));
        delay(DELAY_SPINS);
    }
    console_line(CONSOLE, "userspace ok");
    let _ = sys_recv(ECHO);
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
