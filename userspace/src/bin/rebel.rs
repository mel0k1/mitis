#![no_std]
#![no_main]

use core::panic::PanicInfo;
use userspace::{console_line, sys_exit};

const CONSOLE: u64 = 0;

const KERNEL_HEAP: u64 = 0xffff_c000_0000_0000;

fn poke(addr: u64) {
    unsafe {
        (addr as usize as *mut u64).write_volatile(0xdead_beef_cafe_babe);
    }
}

fn main() {
    console_line(CONSOLE, "[rebel] poking the kernel");
    poke(KERNEL_HEAP);
    console_line(CONSOLE, "[rebel] unreachable");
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
