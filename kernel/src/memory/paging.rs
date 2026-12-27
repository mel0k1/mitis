use crate::boot::info;
use x86_64::PhysAddr;

pub const HEAP_BASE: u64 = 0xffff_c000_0000_0000;
pub const HEAP_SIZE: u64 = 64 * 1024 * 1024;

pub fn phys_to_virt(phys: PhysAddr) -> usize {
    (phys.as_u64() + info().hhdm_offset) as usize
}

pub fn zero_frame(phys: PhysAddr) {
    let base = phys_to_virt(phys) as *mut u8;
    unsafe {
        core::ptr::write_bytes(base, 0, 4096);
    }
}

fn table_at(phys: PhysAddr) -> &'static mut x86_64::structures::paging::PageTable {
    unsafe { &mut *(phys_to_virt(phys) as *mut x86_64::structures::paging::PageTable) }
}

pub fn map_heap() {
    use x86_64::registers::control::Cr3;
    use x86_64::structures::paging::{PageTable, PageTableFlags};

    let (cr3, _) = Cr3::read();
    let i4 = ((HEAP_BASE >> 39) & 0x1ff) as usize;
    let i3 = ((HEAP_BASE >> 30) & 0x1ff) as usize;
    let i2 = ((HEAP_BASE >> 21) & 0x1ff) as usize;
    let link = PageTableFlags::PRESENT | PageTableFlags::WRITABLE;
    let leaf = link | PageTableFlags::HUGE_PAGE;

    let p4: &'static mut PageTable = table_at(cr3.start_address());
    if !p4[i4].flags().contains(PageTableFlags::PRESENT) {
        let frame = crate::memory::frame::alloc_frame().expect("no frame for the heap p3 table");
        zero_frame(frame);
        p4[i4].set_addr(frame, link);
    }

    let p3_phys = PhysAddr::new(p4[i4].addr().as_u64());
    let p3: &'static mut PageTable = table_at(p3_phys);
    if !p3[i3].flags().contains(PageTableFlags::PRESENT) {
        let frame = crate::memory::frame::alloc_frame().expect("no frame for the heap p2 table");
        zero_frame(frame);
        p3[i3].set_addr(frame, link);
    }

    let p2_phys = PhysAddr::new(p3[i3].addr().as_u64());
    let p2: &'static mut PageTable = table_at(p2_phys);
    let pages = (HEAP_SIZE / (2 * 1024 * 1024)) as usize;
    for offset in 0..pages {
        let entry = &mut p2[i2 + offset];
        if entry.flags().contains(PageTableFlags::PRESENT) {
            panic!("heap region overlaps an existing mapping");
        }
        let frame = crate::memory::frame::alloc_huge_frame().expect("no frame for the heap");
        entry.set_addr(frame, leaf);
    }
}
