use crate::arch::cpu::{in8, in16, in32, out8, out16, out32};
use crate::arch::pci;
use crate::arch::pic;
use crate::memory::frame::alloc_frame;
use crate::memory::paging;
use crate::println;
use crate::task;
use crate::task::ipc::{self, CapObject, Rights};
use alloc::vec::Vec;
use spin::Mutex;
use x86_64::PhysAddr;
use x86_64::structures::paging::PageTableFlags;

pub const ERR_BAD_SLOT: u64 = 1;
pub const ERR_NO_RIGHTS: u64 = 2;
pub const ERR_BAD_PORT: u64 = 5;
pub const ERR_BAD_BAR: u64 = 7;
pub const ERR_NO_FRAME: u64 = 8;

const MMIO_VA_BASE: u64 = 0x10_0000_0000;
const DMA_VA_BASE: u64 = 0x20_0000_0000;
const PAGE: u64 = 4096;
const MAX_DMA_PAGES: u64 = 64;

static MMIO_CURSOR: Mutex<u64> = Mutex::new(MMIO_VA_BASE);
static DMA_CURSOR: Mutex<u64> = Mutex::new(DMA_VA_BASE);

struct Binding {
    irq: u8,
    endpoint: usize,
    pending: bool,
}

static ROUTER: Mutex<Vec<Option<Binding>>> = Mutex::new(Vec::new());

fn device_cap(slot: usize) -> Result<usize, u64> {
    match ipc::read_cap(slot) {
        Ok(cap) => match cap.object {
            CapObject::Device(index) if cap.rights.contains(Rights::USE) => Ok(index),
            _ => Err(ERR_NO_RIGHTS),
        },
        Err(_) => Err(ERR_BAD_SLOT),
    }
}

fn ioport_cap(slot: usize) -> Result<(u16, u16), u64> {
    match ipc::read_cap(slot) {
        Ok(cap) => match cap.object {
            CapObject::IOPort(base, len) if cap.rights.contains(Rights::USE) => Ok((base, len)),
            _ => Err(ERR_NO_RIGHTS),
        },
        Err(_) => Err(ERR_BAD_SLOT),
    }
}

fn irq_cap(slot: usize) -> Result<u8, u64> {
    match ipc::read_cap(slot) {
        Ok(cap) => match cap.object {
            CapObject::Irq(irq) if cap.rights.contains(Rights::USE) => Ok(irq),
            _ => Err(ERR_NO_RIGHTS),
        },
        Err(_) => Err(ERR_BAD_SLOT),
    }
}

fn endpoint_cap(slot: usize) -> Result<usize, u64> {
    match ipc::read_cap(slot) {
        Ok(cap) => match cap.object {
            CapObject::Endpoint(index) => Ok(index),
            _ => Err(ERR_NO_RIGHTS),
        },
        Err(_) => Err(ERR_BAD_SLOT),
    }
}

fn port_granted(port: u16, width: u64, base: u16, len: u16) -> bool {
    let start = u32::from(port);
    let end = start + width as u32;
    end <= u32::from(base) + u32::from(len) && start >= u32::from(base)
}

pub fn port_in(slot: usize, port: u16, width: u64) -> Result<u64, u64> {
    let (base, len) = ioport_cap(slot)?;
    if !port_granted(port, width, base, len) {
        return Err(ERR_BAD_PORT);
    }
    match width {
        1 => Ok(u64::from(in8(port))),
        2 => Ok(u64::from(in16(port))),
        4 => Ok(u64::from(in32(port))),
        _ => Err(ERR_BAD_PORT),
    }
}

pub fn port_out(slot: usize, port: u16, width: u64, value: u64) -> Result<(), u64> {
    let (base, len) = ioport_cap(slot)?;
    if !port_granted(port, width, base, len) {
        return Err(ERR_BAD_PORT);
    }
    match width {
        1 => out8(port, value as u8),
        2 => out16(port, value as u16),
        4 => out32(port, value as u32),
        _ => return Err(ERR_BAD_PORT),
    }
    Ok(())
}

pub fn bind_irq(irq_slot: usize, endpoint_slot: usize) -> Result<(), u64> {
    let irq = irq_cap(irq_slot)?;
    let endpoint = endpoint_cap(endpoint_slot)?;
    let mut router = ROUTER.lock();
    while router.len() <= irq as usize {
        router.push(None);
    }
    router[irq as usize] = Some(Binding {
        irq,
        endpoint,
        pending: false,
    });
    pic::unmask(irq);
    Ok(())
}

pub fn notify(irq: u8) {
    let endpoint = {
        let router = ROUTER.lock();
        match router.get(irq as usize) {
            Some(Some(entry)) => Some(entry.endpoint),
            _ => None,
        }
    };
    let Some(endpoint) = endpoint else {
        return;
    };
    let message = [u64::from(irq), 0, 0, 0];
    if task::wake_irq_receiver(endpoint, message) {
        return;
    }
    if let Some(slot) = ROUTER.lock().get_mut(irq as usize) {
        if let Some(entry) = slot {
            entry.pending = true;
        }
    }
}

pub fn take_irq(endpoint: usize) -> Option<ipc::Message> {
    let mut router = ROUTER.lock();
    let position = router.iter().position(
        |slot| matches!(slot, Some(entry) if entry.endpoint == endpoint && entry.pending),
    )?;
    let slot = router.get_mut(position)?;
    let entry = slot.as_mut()?;
    entry.pending = false;
    Some([u64::from(entry.irq), 0, 0, 0])
}

pub fn map_bar(device_slot: usize, bar_index: u64) -> Result<(u64, u64), u64> {
    let device = device_cap(device_slot)?;
    let bar = pci::get(device)
        .and_then(|entry| entry.bars.get(bar_index as usize).copied().flatten())
        .ok_or(ERR_BAD_BAR)?;
    if bar.io {
        return Err(ERR_BAD_BAR);
    }
    let pages = (bar.size + PAGE - 1) / PAGE;
    let base_va = {
        let mut cursor = MMIO_CURSOR.lock();
        let value = *cursor;
        *cursor += pages * PAGE;
        value
    };
    let flags = PageTableFlags::PRESENT
        | PageTableFlags::WRITABLE
        | PageTableFlags::NO_EXECUTE
        | PageTableFlags::NO_CACHE
        | PageTableFlags::USER_ACCESSIBLE;
    for offset in 0..pages {
        paging::map_device_page(
            base_va + offset * PAGE,
            PhysAddr::new(bar.base + offset * PAGE),
            flags,
        );
    }
    println!(
        "[dev] pci {}:{}:{} bar {} at {:#x} {} pages",
        pci::get(device).map(|d| d.bus).unwrap_or(0),
        pci::get(device).map(|d| d.slot).unwrap_or(0),
        pci::get(device).map(|d| d.func).unwrap_or(0),
        bar_index,
        base_va,
        pages
    );
    Ok((base_va, bar.size))
}

pub fn dma_alloc(device_slot: usize, pages: u64) -> Result<(u64, u64), u64> {
    device_cap(device_slot)?;
    if pages == 0 || pages > MAX_DMA_PAGES {
        return Err(ERR_NO_FRAME);
    }
    let base_va = {
        let mut cursor = DMA_CURSOR.lock();
        let value = *cursor;
        *cursor += pages * PAGE;
        value
    };
    let flags = PageTableFlags::PRESENT
        | PageTableFlags::WRITABLE
        | PageTableFlags::NO_EXECUTE
        | PageTableFlags::USER_ACCESSIBLE;
    let mut first_phys = None;
    for offset in 0..pages {
        let frame = alloc_frame().ok_or(ERR_NO_FRAME)?;
        paging::zero_frame(frame);
        paging::map_device_page(base_va + offset * PAGE, frame, flags);
        if first_phys.is_none() {
            first_phys = Some(frame);
        }
    }
    Ok((base_va, first_phys.map(|frame| frame.as_u64()).unwrap_or(0)))
}
