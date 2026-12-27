use crate::arch::cpu::out8;
use spin::Mutex;

const PIT_FREQUENCY: u32 = 1_193_182;
const TICK_HZ: u32 = 100;

static UPTIME_MS: Mutex<u64> = Mutex::new(0);

pub fn init() {
    let divisor = (PIT_FREQUENCY / TICK_HZ) as u16;
    out8(0x43, 0x36);
    out8(0x40, divisor as u8);
    out8(0x40, (divisor >> 8) as u8);
}

pub fn tick() {
    *UPTIME_MS.lock() += 1000 / u64::from(TICK_HZ);
}

pub fn uptime_ms() -> u64 {
    *UPTIME_MS.lock()
}
