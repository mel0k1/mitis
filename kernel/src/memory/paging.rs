use crate::boot::info;
use crate::memory::frame::{alloc_frame, alloc_huge_frame, free_frame};
use crate::println;
use x86_64::PhysAddr;
use x86_64::instructions::tlb;
use x86_64::registers::control::{Cr3, Cr3Flags};
use x86_64::structures::paging::{PageTable, PageTableFlags, PhysFrame};

pub const HEAP_BASE: u64 = 0xffff_c000_0000_0000;
pub const HEAP_SIZE: u64 = 64 * 1024 * 1024;
const TEST_BASE: u64 = 0xffff_b000_0000_0000;

fn link_flags() -> PageTableFlags {
    PageTableFlags::PRESENT | PageTableFlags::WRITABLE
}

fn user_link_flags() -> PageTableFlags {
    link_flags() | PageTableFlags::USER_ACCESSIBLE
}

fn leaf_flags() -> PageTableFlags {
    link_flags() | PageTableFlags::HUGE_PAGE
}

pub fn phys_to_virt(phys: PhysAddr) -> usize {
    (phys.as_u64() + info().hhdm_offset) as usize
}

pub fn zero_frame(phys: PhysAddr) {
    let base = phys_to_virt(phys) as *mut u8;
    unsafe {
        core::ptr::write_bytes(base, 0, 4096);
    }
}

fn table_at(phys: PhysAddr) -> &'static mut PageTable {
    unsafe { &mut *(phys_to_virt(phys) as *mut PageTable) }
}

struct Indexes {
    p4: usize,
    p3: usize,
    p2: usize,
    p1: usize,
}

fn indexes(virt: u64) -> Indexes {
    Indexes {
        p4: ((virt >> 39) & 0x1ff) as usize,
        p3: ((virt >> 30) & 0x1ff) as usize,
        p2: ((virt >> 21) & 0x1ff) as usize,
        p1: ((virt >> 12) & 0x1ff) as usize,
    }
}

fn root() -> &'static mut PageTable {
    table_at(Cr3::read().0.start_address())
}

fn ensure_child(
    table: &mut PageTable,
    index: usize,
    link: PageTableFlags,
) -> &'static mut PageTable {
    if !table[index].flags().contains(PageTableFlags::PRESENT) {
        let child = alloc_frame().expect("no frame for a page table");
        zero_frame(child);
        table[index].set_addr(child, link);
    }
    table_at(table[index].addr())
}

pub fn init() {
    let (old_root, _) = Cr3::read();
    let new_root = alloc_frame().expect("no frame for the root page table");
    zero_frame(new_root);
    let old_table = table_at(old_root.start_address());
    let new_table = table_at(new_root);
    for index in 0..512 {
        new_table[index] = old_table[index].clone();
    }
    map_heap_into(new_table);
    let root_frame = PhysFrame::from_start_address(new_root).expect("bad root frame address");
    unsafe {
        Cr3::write(root_frame, Cr3Flags::empty());
    }
}

fn map_heap_into(root_table: &mut PageTable) {
    let index = ((HEAP_BASE >> 39) & 0x1ff) as usize;
    if root_table[index].flags().contains(PageTableFlags::PRESENT) {
        panic!("heap region overlaps an existing mapping");
    }
    let p3_frame = alloc_frame().expect("no frame for the heap p3 table");
    zero_frame(p3_frame);
    root_table[index].set_addr(p3_frame, link_flags());
    let p3 = table_at(p3_frame);
    let p2_frame = alloc_frame().expect("no frame for the heap p2 table");
    zero_frame(p2_frame);
    p3[0].set_addr(p2_frame, link_flags());
    let p2 = table_at(p2_frame);
    let pages = (HEAP_SIZE / (2 * 1024 * 1024)) as usize;
    for offset in 0..pages {
        let huge = alloc_huge_frame().expect("no frame for the heap");
        p2[offset].set_addr(huge, leaf_flags());
    }
}

pub fn map_page(virt: u64, frame: PhysAddr, flags: PageTableFlags) {
    let i = indexes(virt);
    let p3 = ensure_child(root(), i.p4, link_flags());
    let p2 = ensure_child(p3, i.p3, link_flags());
    let p1 = ensure_child(p2, i.p2, link_flags());
    p1[i.p1].set_addr(frame, flags);
    tlb::flush_all();
}

pub fn map_user_page(virt: u64, frame: PhysAddr, flags: PageTableFlags) {
    let i = indexes(virt);
    let p3 = ensure_child(root(), i.p4, user_link_flags());
    let p2 = ensure_child(p3, i.p3, user_link_flags());
    let p1 = ensure_child(p2, i.p2, user_link_flags());
    p1[i.p1].set_addr(frame, flags);
    tlb::flush_all();
}

pub fn map_device_page(virt: u64, frame: PhysAddr, flags: PageTableFlags) {
    map_user_page(virt, frame, flags);
}

pub fn unmap_page(virt: u64) -> Option<PhysAddr> {
    let i = indexes(virt);
    let p4 = root();
    if !p4[i.p4].flags().contains(PageTableFlags::PRESENT) {
        return None;
    }
    let p3 = table_at(p4[i.p4].addr());
    if !p3[i.p3].flags().contains(PageTableFlags::PRESENT) {
        return None;
    }
    let p2 = table_at(p3[i.p3].addr());
    if !p2[i.p2].flags().contains(PageTableFlags::PRESENT) {
        return None;
    }
    let p1 = table_at(p2[i.p2].addr());
    let entry = &mut p1[i.p1];
    if !entry.flags().contains(PageTableFlags::PRESENT) {
        return None;
    }
    let frame = entry.addr();
    entry.set_addr(PhysAddr::new(0), PageTableFlags::empty());
    tlb::flush_all();
    Some(frame)
}

pub fn self_test() {
    let page_frame = alloc_frame().expect("self-test: no frame");
    zero_frame(page_frame);
    let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE;
    map_page(TEST_BASE, page_frame, flags);
    let cell = TEST_BASE as *mut u64;
    unsafe {
        cell.write_volatile(0xfeed_beef_cafe_1234);
    }
    let value = unsafe { cell.read_volatile() };
    assert_eq!(
        value, 0xfeed_beef_cafe_1234,
        "mapped page lost the written value"
    );
    let back = unmap_page(TEST_BASE).expect("self-test: mapping missing");
    assert_eq!(back, page_frame, "self-test: unmap returned another frame");
    free_frame(back);
    let reused = alloc_frame().expect("self-test: no frame after free");
    assert_eq!(
        reused, page_frame,
        "self-test: freed frame was not returned"
    );
    println!("[paging] self-test ok");
}
