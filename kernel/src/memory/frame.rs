use crate::boot::{MAX_REGIONS, info};
use alloc::vec::Vec;
use spin::Mutex;
use x86_64::PhysAddr;

const PAGE_SIZE: u64 = 4096;
const HUGE_PAGE_SIZE: u64 = 2 * 1024 * 1024;

static FREE_FRAMES: Mutex<Vec<u64>> = Mutex::new(Vec::new());

struct FrameAllocator {
    regions: [(u64, u64); MAX_REGIONS],
    count: usize,
    current: usize,
    next: u64,
}

impl FrameAllocator {
    const EMPTY: FrameAllocator = FrameAllocator {
        regions: [(0, 0); MAX_REGIONS],
        count: 0,
        current: 0,
        next: 0,
    };

    fn take(&mut self, size: u64, align: u64) -> Option<u64> {
        while self.current < self.count {
            let (base, end) = self.regions[self.current];
            if self.next < base {
                self.next = base;
            }
            let candidate = align_up(self.next, align);
            if candidate + size <= end {
                self.next = candidate + size;
                return Some(candidate);
            }
            self.current += 1;
            if self.current < self.count {
                self.next = self.regions[self.current].0;
            }
        }
        None
    }
}

fn align_up(value: u64, align: u64) -> u64 {
    (value + align - 1) & !(align - 1)
}

static FRAMES: Mutex<FrameAllocator> = Mutex::new(FrameAllocator::EMPTY);

pub fn init() {
    let info = info();
    let mut allocator = FrameAllocator::EMPTY;
    for region in info.regions.iter().take(info.region_count) {
        if allocator.count >= MAX_REGIONS {
            break;
        }
        allocator.regions[allocator.count] = (region.base, region.base + region.length);
        allocator.count += 1;
    }
    *FRAMES.lock() = allocator;
}

pub fn alloc_frame() -> Option<PhysAddr> {
    if let Some(addr) = FREE_FRAMES.lock().pop() {
        return Some(PhysAddr::new(addr));
    }
    FRAMES.lock().take(PAGE_SIZE, PAGE_SIZE).map(PhysAddr::new)
}

pub fn free_frame(addr: PhysAddr) {
    FREE_FRAMES.lock().push(addr.as_u64());
}

pub fn alloc_huge_frame() -> Option<PhysAddr> {
    FRAMES
        .lock()
        .take(HUGE_PAGE_SIZE, HUGE_PAGE_SIZE)
        .map(PhysAddr::new)
}

pub fn usable_bytes() -> u64 {
    let allocator = FRAMES.lock();
    let mut total = 0u64;
    for (base, end) in allocator.regions.iter().take(allocator.count) {
        total += end - base;
    }
    total
}

pub fn usable_mib() -> u64 {
    usable_bytes() / (1024 * 1024)
}

pub fn free_frames() -> usize {
    let freed = FREE_FRAMES.lock().len();
    let allocator = FRAMES.lock();
    let mut remaining = 0usize;
    for index in allocator.current..allocator.count {
        let (base, end) = allocator.regions[index];
        let cursor = if index == allocator.current {
            allocator.next.max(base)
        } else {
            base
        };
        if end > cursor {
            remaining += ((end - cursor) / PAGE_SIZE) as usize;
        }
    }
    freed + remaining
}
