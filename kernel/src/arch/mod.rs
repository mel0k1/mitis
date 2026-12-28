pub mod cpu;
pub mod gdt;
pub mod idt;
pub mod keyboard;
pub mod pci;
pub mod pic;
pub mod pit;
pub mod serial;
pub mod trap;

pub fn init() {
    gdt::init();
    idt::init();
    pic::init();
    pit::init();
    pci::init();
}
