#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

mod arch;
mod boot;
mod console;
mod font;
mod memory;

use core::panic::PanicInfo;

#[panic_handler]
fn on_panic(info: &PanicInfo) -> ! {
    console::panic_log(info);
    loop {
        x86_64::instructions::hlt();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    boot::init();
    arch::serial::init();
    console::init();
    println!("mitis 0.1.0");
    memory::init();
    arch::init();
    loop {
        x86_64::instructions::hlt();
    }
}
