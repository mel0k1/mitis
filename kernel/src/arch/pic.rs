use crate::arch::cpu::{in8, out8};

const MASTER_COMMAND: u16 = 0x20;
const MASTER_DATA: u16 = 0x21;
const SLAVE_COMMAND: u16 = 0xa0;
const SLAVE_DATA: u16 = 0xa1;

const ICW1_INIT: u8 = 0x10;
const ICW1_ICW4: u8 = 0x01;
const ICW4_8086: u8 = 0x01;

const MASTER_OFFSET: u8 = 0x20;
const SLAVE_OFFSET: u8 = 0x28;

const MASTER_MASK: u8 = 0xff;
const SLAVE_MASK: u8 = 0xff;
const CASCADE_IRQ: u8 = 2;

pub fn init() {
    out8(MASTER_COMMAND, ICW1_INIT | ICW1_ICW4);
    out8(SLAVE_COMMAND, ICW1_INIT | ICW1_ICW4);
    out8(MASTER_DATA, MASTER_OFFSET);
    out8(SLAVE_DATA, SLAVE_OFFSET);
    out8(MASTER_DATA, 0x04);
    out8(SLAVE_DATA, 0x02);
    out8(MASTER_DATA, ICW4_8086);
    out8(SLAVE_DATA, ICW4_8086);
    out8(MASTER_DATA, MASTER_MASK);
    out8(SLAVE_DATA, SLAVE_MASK);
    unmask(0);
}

fn clear_bit(value: u8, irq: u8) -> u8 {
    value & !(1 << irq)
}

pub fn unmask(irq: u8) {
    if irq < 8 {
        out8(MASTER_DATA, clear_bit(in8(MASTER_DATA), irq));
    } else {
        out8(SLAVE_DATA, clear_bit(in8(SLAVE_DATA), irq - 8));
        out8(MASTER_DATA, clear_bit(in8(MASTER_DATA), CASCADE_IRQ));
    }
}

pub fn end_of_interrupt(irq: u8) {
    if irq >= 8 {
        out8(SLAVE_COMMAND, 0x20);
    }
    out8(MASTER_COMMAND, 0x20);
}
