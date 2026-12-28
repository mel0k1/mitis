#![no_std]
#![no_main]

use core::panic::PanicInfo;
use userspace::{
    console_line, sys_exit, sys_recv, sys_send, sys_xfree, sys_xnew, sys_xread, sys_xsend,
    sys_xwrite,
};

const CONSOLE: u64 = 0;
const ECHO: u64 = 1;

const ROUNDS: u64 = 4;
const DELAY_SPINS: u64 = 10_000_000;
const XLINE: &[u8] = b"XHEAP LINE OK";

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
    exchange_demo();
    let _ = sys_recv(ECHO);
}

fn exchange_demo() {
    let Ok(handle) = sys_xnew(XLINE.len() as u64) else {
        console_line(CONSOLE, "xheap alloc failed");
        return;
    };
    if sys_xwrite(handle, XLINE.as_ptr() as u64, XLINE.len() as u64).is_err() {
        console_line(CONSOLE, "xheap write failed");
        return;
    }
    if sys_xsend(CONSOLE, handle, 0, 0, 0) != 0 {
        console_line(CONSOLE, "xheap send failed");
        return;
    }
    let send_denied = sys_xsend(CONSOLE, handle, 0, 0, 0) != 0;
    let read_denied = sys_xread(handle, 0, 4).is_err();
    let free_denied = sys_xfree(handle).is_err();
    if send_denied && read_denied && free_denied {
        console_line(CONSOLE, "ownership enforced");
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
