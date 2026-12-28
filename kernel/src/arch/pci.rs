use crate::arch::cpu::{in32, out32};
use crate::println;
use alloc::vec::Vec;
use spin::Mutex;

const CONFIG_ADDRESS: u16 = 0xcf8;
const CONFIG_DATA: u16 = 0xcfc;
const MAX_BUS: u8 = 255;
const MAX_SLOT: u8 = 32;
const MAX_FUNC: u8 = 8;
const MAX_BAR: usize = 6;

#[derive(Clone, Copy)]
pub struct Bar {
    pub base: u64,
    pub io: bool,
    pub size: u64,
}

#[derive(Clone, Copy)]
pub struct Device {
    pub bus: u8,
    pub slot: u8,
    pub func: u8,
    pub class: u8,
    pub subclass: u8,
    pub bars: [Option<Bar>; MAX_BAR],
    pub irq_pin: u8,
    pub irq_line: u8,
}

static DEVICES: Mutex<Vec<Device>> = Mutex::new(Vec::new());

fn address(bus: u8, slot: u8, func: u8, offset: u32) -> u32 {
    0x8000_0000
        | ((bus as u32) << 16)
        | ((slot as u32) << 11)
        | ((func as u32) << 8)
        | (offset & 0xfc)
}

fn read(bus: u8, slot: u8, func: u8, offset: u32) -> u32 {
    out32(CONFIG_ADDRESS, address(bus, slot, func, offset));
    in32(CONFIG_DATA)
}

fn write(bus: u8, slot: u8, func: u8, offset: u32, value: u32) {
    out32(CONFIG_ADDRESS, address(bus, slot, func, offset));
    out32(CONFIG_DATA, value);
}

fn probe_bar(bus: u8, slot: u8, func: u8, index: usize) -> Option<(Bar, usize)> {
    let offset = 0x10 + (index as u32) * 4;
    let low = read(bus, slot, func, offset);
    if low == 0 || low == 0xffff_ffff {
        return None;
    }
    let io = low & 1 == 1;
    let mask: u32 = if io { 0xffff_fffc } else { 0xffff_fff0 };
    write(bus, slot, func, offset, 0xffff_ffff);
    let sized = read(bus, slot, func, offset);
    write(bus, slot, func, offset, low);
    if sized == 0 {
        return None;
    }
    let mut base = u64::from(low & mask);
    let mut steps = 1;
    if !io && low & 0x6 == 0x4 {
        let high = read(bus, slot, func, offset + 4);
        base |= (high as u64) << 32;
        steps = 2;
    }
    let size = !(u64::from(sized & mask)) + 1;
    Some((Bar { base, io, size }, steps))
}

pub fn init() {
    let mut devices = DEVICES.lock();
    for bus in 0..MAX_BUS {
        for slot in 0..MAX_SLOT {
            for func in 0..MAX_FUNC {
                let id = read(bus, slot, func, 0);
                if id & 0xffff == 0xffff {
                    continue;
                }
                let class_dword = read(bus, slot, func, 0x08);
                let mut bars = [None; MAX_BAR];
                let mut index = 0;
                while index < MAX_BAR {
                    match probe_bar(bus, slot, func, index) {
                        Some((bar, steps)) => {
                            bars[index] = Some(bar);
                            index += steps;
                        }
                        None => index += 1,
                    }
                }
                let pin_dword = read(bus, slot, func, 0x3c);
                let device = Device {
                    bus,
                    slot,
                    func,
                    class: ((class_dword >> 24) & 0xff) as u8,
                    subclass: ((class_dword >> 16) & 0xff) as u8,
                    bars,
                    irq_pin: ((pin_dword >> 24) & 0xff) as u8,
                    irq_line: ((pin_dword >> 16) & 0xff) as u8,
                };
                println!(
                    "[pci] {}:{}:{} class {:02x}{:02x}",
                    device.bus, device.slot, device.func, device.class, device.subclass
                );
                devices.push(device);
            }
        }
    }
    println!("[pci] {} devices", devices.len());
}

pub fn get(index: usize) -> Option<Device> {
    DEVICES.lock().get(index).copied()
}

pub fn find(class: u8, subclass: u8) -> Option<usize> {
    DEVICES
        .lock()
        .iter()
        .position(|device| device.class == class && device.subclass == subclass)
}
