use x86_64::instructions::hlt;
use x86_64::instructions::interrupts;
use x86_64::instructions::port::Port;

pub fn halt() -> ! {
    loop {
        hlt();
    }
}

pub fn idle() {
    interrupts::enable_and_hlt();
}

pub fn out8(port: u16, value: u8) {
    unsafe { Port::<u8>::new(port).write(value) };
}

pub fn in8(port: u16) -> u8 {
    unsafe { Port::<u8>::new(port).read() }
}
