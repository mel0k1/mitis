use crate::memory::frame::alloc_frame;
use crate::memory::paging;
use crate::println;
use crate::task;
use alloc::vec::Vec;
use spin::Mutex;
use x86_64::structures::paging::PageTableFlags;

pub const ERR_XHEAP: u64 = 9;
pub const ERR_XBOUND: u64 = 10;

const SLOT_SIZE: usize = 512;
const SLOT_DATA: usize = SLOT_SIZE - 8;
const SLOT_COUNT: usize = 32;
const SLOT_PAGES: usize = 4;
const XHEAP_VA: u64 = 0x30_0000_0000;
const USER_LOW: u64 = 0x40_0000;
const USER_HIGH: u64 = 0x100_0000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotState {
    Free,
    Owned,
    InFlight,
}

struct Slot {
    epoch: u32,
    owner: u64,
    state: SlotState,
}

struct Exchange {
    slots: Vec<Slot>,
    base: usize,
}

static EXCHANGE: Mutex<Option<Exchange>> = Mutex::new(None);

pub fn init() {
    let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE;
    let mut va = XHEAP_VA;
    for _ in 0..SLOT_PAGES {
        let Some(frame) = alloc_frame() else {
            println!("[xheap] no frames");
            return;
        };
        paging::zero_frame(frame);
        paging::map_device_page(va, frame, flags);
        va += 4096;
    }
    let mut slots = Vec::new();
    for _ in 0..SLOT_COUNT {
        slots.push(Slot {
            epoch: 1,
            owner: 0,
            state: SlotState::Free,
        });
    }
    *EXCHANGE.lock() = Some(Exchange {
        slots,
        base: XHEAP_VA as usize,
    });
    println!("[xheap] {} slots at {:#x}", SLOT_COUNT, XHEAP_VA);
}

fn handle_of(index: usize, epoch: u32) -> u64 {
    ((index as u64) << 32) | u64::from(epoch)
}

fn parse(handle: u64) -> Option<(usize, u32)> {
    if handle == 0 {
        return None;
    }
    let index = (handle >> 32) as usize;
    let epoch = handle as u32;
    if index >= SLOT_COUNT || epoch == 0 {
        return None;
    }
    Some((index, epoch))
}

pub fn alloc(owner: u64) -> Result<u64, u64> {
    let mut guard = EXCHANGE.lock();
    let exchange = guard.as_mut().ok_or(ERR_XHEAP)?;
    let index = exchange
        .slots
        .iter()
        .position(|slot| slot.state == SlotState::Free)
        .ok_or(ERR_XHEAP)?;
    let slot = &mut exchange.slots[index];
    slot.state = SlotState::Owned;
    slot.owner = owner;
    unsafe { ((exchange.base + index * SLOT_SIZE) as *mut u64).write_volatile(0) };
    Ok(handle_of(index, slot.epoch))
}

pub fn release(handle: u64, owner: u64) -> Result<(), u64> {
    let mut guard = EXCHANGE.lock();
    let exchange = guard.as_mut().ok_or(ERR_XHEAP)?;
    let (index, epoch) = parse(handle).ok_or(ERR_XHEAP)?;
    let slot = exchange.slots.get_mut(index).ok_or(ERR_XHEAP)?;
    if slot.epoch != epoch || slot.state != SlotState::Owned || slot.owner != owner {
        return Err(ERR_XHEAP);
    }
    slot.state = SlotState::Free;
    slot.epoch = slot.epoch.wrapping_add(1);
    Ok(())
}

pub fn take(handle: u64, owner: u64) -> Result<(), u64> {
    let mut guard = EXCHANGE.lock();
    let exchange = guard.as_mut().ok_or(ERR_XHEAP)?;
    let (index, epoch) = parse(handle).ok_or(ERR_XHEAP)?;
    let slot = exchange.slots.get_mut(index).ok_or(ERR_XHEAP)?;
    if slot.epoch != epoch || slot.state != SlotState::Owned || slot.owner != owner {
        return Err(ERR_XHEAP);
    }
    slot.state = SlotState::InFlight;
    Ok(())
}

pub fn rollback(handle: u64, owner: u64) -> Result<(), u64> {
    let mut guard = EXCHANGE.lock();
    let exchange = guard.as_mut().ok_or(ERR_XHEAP)?;
    let (index, epoch) = parse(handle).ok_or(ERR_XHEAP)?;
    let slot = exchange.slots.get_mut(index).ok_or(ERR_XHEAP)?;
    if slot.epoch != epoch || slot.state != SlotState::InFlight || slot.owner != owner {
        return Err(ERR_XHEAP);
    }
    slot.state = SlotState::Owned;
    Ok(())
}

pub fn deliver(handle: u64, receiver: u64) -> Result<(), u64> {
    let mut guard = EXCHANGE.lock();
    let exchange = guard.as_mut().ok_or(ERR_XHEAP)?;
    let (index, epoch) = parse(handle).ok_or(ERR_XHEAP)?;
    let slot = exchange.slots.get_mut(index).ok_or(ERR_XHEAP)?;
    if slot.epoch != epoch || slot.state != SlotState::InFlight {
        return Err(ERR_XHEAP);
    }
    slot.state = SlotState::Owned;
    slot.owner = receiver;
    Ok(())
}

pub fn abandon(handle: u64) -> Result<(), u64> {
    let mut guard = EXCHANGE.lock();
    let exchange = guard.as_mut().ok_or(ERR_XHEAP)?;
    let (index, epoch) = parse(handle).ok_or(ERR_XHEAP)?;
    let slot = exchange.slots.get_mut(index).ok_or(ERR_XHEAP)?;
    if slot.epoch != epoch || slot.state != SlotState::InFlight {
        return Err(ERR_XHEAP);
    }
    slot.state = SlotState::Free;
    slot.epoch = slot.epoch.wrapping_add(1);
    Ok(())
}

fn user_bounds(va: u64, len: u64) -> bool {
    if len == 0 || len as usize > SLOT_DATA {
        return false;
    }
    va >= USER_LOW
        && va
            .checked_add(len)
            .map(|end| end <= USER_HIGH)
            .unwrap_or(false)
}

pub fn write_user(handle: u64, owner: u64, src_va: u64, len: u64) -> Result<(), u64> {
    let mut guard = EXCHANGE.lock();
    let exchange = guard.as_mut().ok_or(ERR_XHEAP)?;
    let (index, epoch) = parse(handle).ok_or(ERR_XHEAP)?;
    let slot = exchange.slots.get_mut(index).ok_or(ERR_XHEAP)?;
    if slot.epoch != epoch || slot.state != SlotState::Owned || slot.owner != owner {
        return Err(ERR_XHEAP);
    }
    if !user_bounds(src_va, len) {
        return Err(ERR_XBOUND);
    }
    let base = exchange.base + index * SLOT_SIZE;
    unsafe { core::ptr::copy(src_va as *const u8, (base + 8) as *mut u8, len as usize) };
    unsafe { (base as *mut u64).write_volatile(len) };
    Ok(())
}

pub fn read_user(handle: u64, owner: u64, dst_va: u64, len: u64) -> Result<(), u64> {
    let guard = EXCHANGE.lock();
    let exchange = guard.as_ref().ok_or(ERR_XHEAP)?;
    let (index, epoch) = parse(handle).ok_or(ERR_XHEAP)?;
    let slot = exchange.slots.get(index).ok_or(ERR_XHEAP)?;
    if slot.epoch != epoch || slot.state != SlotState::Owned || slot.owner != owner {
        return Err(ERR_XHEAP);
    }
    if !user_bounds(dst_va, len) {
        return Err(ERR_XBOUND);
    }
    let base = exchange.base + index * SLOT_SIZE;
    let stored = unsafe { (base as *const u64).read_volatile() };
    let count = (len as usize).min(stored as usize).min(SLOT_DATA);
    unsafe { core::ptr::copy((base + 8) as *const u8, dst_va as *mut u8, count) };
    Ok(())
}

fn slot_view(handle: u64, owner: u64) -> Option<(usize, usize)> {
    let guard = EXCHANGE.lock();
    let exchange = guard.as_ref()?;
    let (index, epoch) = parse(handle)?;
    let slot = exchange.slots.get(index)?;
    if slot.epoch != epoch || slot.state != SlotState::Owned || slot.owner != owner {
        return None;
    }
    let base = exchange.base + index * SLOT_SIZE;
    let stored = unsafe { (base as *const u64).read_volatile() as usize };
    Some((base, stored.min(SLOT_DATA)))
}

pub struct RRef {
    handle: u64,
}

impl RRef {
    pub fn new() -> Option<RRef> {
        let owner = task::current_id()?;
        let handle = alloc(owner).ok()?;
        Some(RRef { handle })
    }

    pub fn handle(&self) -> u64 {
        self.handle
    }

    pub fn from_delivered(handle: u64) -> Option<RRef> {
        let owner = task::current_id()?;
        slot_view(handle, owner)?;
        Some(RRef { handle })
    }

    pub fn write(&mut self, bytes: &[u8]) -> bool {
        if bytes.len() > SLOT_DATA {
            return false;
        }
        let mut guard = match EXCHANGE.try_lock() {
            Some(guard) => guard,
            None => return false,
        };
        let exchange = match guard.as_mut() {
            Some(exchange) => exchange,
            None => return false,
        };
        let (index, epoch) = match parse(self.handle) {
            Some(parts) => parts,
            None => return false,
        };
        let slot = match exchange.slots.get(index) {
            Some(slot) => slot,
            None => return false,
        };
        if slot.epoch != epoch || slot.state != SlotState::Owned {
            return false;
        }
        let base = exchange.base + index * SLOT_SIZE;
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + 8) as *mut u8, bytes.len())
        };
        unsafe { (base as *mut u64).write_volatile(bytes.len() as u64) };
        true
    }

    pub fn as_slice(&self) -> Option<&'static [u8]> {
        let owner = task::current_id()?;
        let (base, len) = slot_view(self.handle, owner)?;
        Some(unsafe { core::slice::from_raw_parts((base + 8) as *const u8, len) })
    }
}

impl Drop for RRef {
    fn drop(&mut self) {
        if let Some(owner) = task::current_id() {
            let _ = release(self.handle, owner);
        }
    }
}
