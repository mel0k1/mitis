#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

extern crate alloc;

mod arch;
mod boot;
mod console;
mod demo;
mod dev;
mod font;
mod memory;
mod shell;
mod task;
mod user;

use core::panic::PanicInfo;

#[panic_handler]
fn on_panic(info: &PanicInfo) -> ! {
    console::panic_log(info);
    arch::cpu::halt();
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    arch::serial::init();
    println!("[boot] serial up");
    boot::init();
    console::init();
    println!(
        "[boot] usable regions {} framebuffer {}",
        boot::info().region_count,
        boot::info().framebuffer.is_some()
    );
    memory::init();
    arch::init();
    println!("mitis 0.1.0");
    task::spawn("shell", task::Priority::Normal, shell::run);
    task::spawn("pulse", task::Priority::High, demo::pulse);
    task::spawn("t1", task::Priority::Normal, demo::ticker_a);
    task::spawn("t2", task::Priority::Normal, demo::ticker_b);
    task::spawn("mon", task::Priority::Normal, demo::monitor);
    task::spawn("server", task::Priority::Normal, demo::server);
    task::spawn("root", task::Priority::Normal, demo::root);
    task::spawn("idle", task::Priority::Idle, demo::idle);
    task::start()
}
