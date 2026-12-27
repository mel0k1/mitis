pub mod cpu;
pub mod gdt;
pub mod idt;
pub mod keyboard;
pub mod pic;
pub mod pit;
pub mod serial;

pub fn init() {
    gdt::init();
    idt::init();
    pic::init();
    pit::init();
    x86_64::instructions::interrupts::enable();
}
