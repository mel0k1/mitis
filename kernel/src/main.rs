#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

mod boot;

use core::panic::PanicInfo;

#[panic_handler]
fn on_panic(_info: &PanicInfo) -> ! {
    loop {
        x86_64::instructions::hlt();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    boot::init();
    loop {
        x86_64::instructions::hlt();
    }
}
