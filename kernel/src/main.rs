#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

mod arch;
mod boot;
mod console;
mod font;
mod memory;
mod shell;

use core::panic::PanicInfo;

#[panic_handler]
fn on_panic(info: &PanicInfo) -> ! {
    console::panic_log(info);
    arch::cpu::halt();
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    boot::init();
    arch::serial::init();
    console::init();
    memory::init();
    arch::init();
    println!("mitis 0.1.0");
    shell::run()
}
