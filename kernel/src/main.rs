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
mod nfetch;
mod shell;
mod smp;
mod task;
mod user;
mod xheap;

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
    xheap::init();
    arch::init();
    println!("mitis 0.1.0");
    smp::init();
    task::spawn("pulse", task::Priority::High, demo::pulse);
    task::spawn("t1", task::Priority::Normal, demo::ticker_a);
    task::spawn("t2", task::Priority::Normal, demo::ticker_b);
    task::spawn("mon", task::Priority::Normal, demo::monitor);
    task::spawn("server", task::Priority::Normal, demo::server);
    task::spawn("root", task::Priority::Normal, demo::root);
    task::spawn("xprod", task::Priority::Normal, demo::xprod);
    task::spawn_with_sc(
        "hog",
        task::Priority::Normal,
        task::SchedulingContext::budget(demo::HOG_BUDGET_TICKS, demo::HOG_PERIOD_TICKS),
        demo::hog,
        alloc::vec::Vec::new(),
    );
    task::spawn_with_sc(
        "msrv",
        task::Priority::Normal,
        task::SchedulingContext::passive(),
        demo::mcs_server,
        alloc::vec::Vec::new(),
    );
    task::spawn("sreport", task::Priority::Normal, demo::sc_report);
    task::spawn("vmk0", task::Priority::Normal, demo::vmk0);
    task::spawn("vmk1", task::Priority::Normal, demo::vmk1);
    task::spawn("vmcheck", task::Priority::Normal, demo::vmcheck);
    task::spawn("smpd", task::Priority::Normal, smp::demo);
    task::spawn("nfd", task::Priority::Normal, nfetch::demo);
    task::spawn("idle", task::Priority::Idle, demo::idle);
    task::start()
}
