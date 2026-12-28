use crate::arch::cpu::out8;
use core::sync::atomic::{AtomicU64, Ordering};

const PIT_FREQUENCY: u32 = 1_193_182;
const TICK_HZ: u32 = 100;
pub const TICK_MS: u64 = 1000 / TICK_HZ as u64;

static UPTIME_MS: AtomicU64 = AtomicU64::new(0);

pub fn init() {
    let divisor = (PIT_FREQUENCY / TICK_HZ) as u16;
    out8(0x43, 0x36);
    out8(0x40, divisor as u8);
    out8(0x40, (divisor >> 8) as u8);
}

pub fn advance() {
    UPTIME_MS.fetch_add(TICK_MS, Ordering::Relaxed);
}

pub fn uptime_ms() -> u64 {
    UPTIME_MS.load(Ordering::Relaxed)
}
