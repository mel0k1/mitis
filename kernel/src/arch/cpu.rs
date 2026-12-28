use x86_64::instructions::hlt;
use x86_64::instructions::port::Port;

pub fn halt() -> ! {
    loop {
        hlt();
    }
}

pub fn out8(port: u16, value: u8) {
    unsafe { Port::<u8>::new(port).write(value) };
}

pub fn in8(port: u16) -> u8 {
    unsafe { Port::<u8>::new(port).read() }
}

pub fn out16(port: u16, value: u16) {
    unsafe { Port::<u16>::new(port).write(value) };
}

pub fn in16(port: u16) -> u16 {
    unsafe { Port::<u16>::new(port).read() }
}

pub fn out32(port: u16, value: u32) {
    unsafe { Port::<u32>::new(port).write(value) };
}

pub fn in32(port: u16) -> u32 {
    unsafe { Port::<u32>::new(port).read() }
}
