use crate::memory::frame::alloc_frame;
use crate::memory::paging;
use crate::task;
use crate::task::ipc::Capability;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use goblin::elf::Elf;
use goblin::elf::program_header::{PF_W, PF_X, PT_LOAD, ProgramHeader};
use x86_64::structures::paging::PageTableFlags;

pub const INIT_ELF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/x86_64-unknown-none/release/init"
));

pub const PS2_ELF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/x86_64-unknown-none/release/ps2"
));

pub const ATA_ELF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/x86_64-unknown-none/release/ata"
));

pub const NVME_ELF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/x86_64-unknown-none/release/nvme"
));

pub const BLKTEST_ELF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/x86_64-unknown-none/release/blktest"
));

pub const REBEL_ELF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/x86_64-unknown-none/release/rebel"
));

pub const VMA_ELF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/x86_64-unknown-none/release/vma"
));

pub const VMB_ELF: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/x86_64-unknown-none/release/vmb"
));

const USER_BASE: u64 = 0x40_0000;
const USER_LIMIT: u64 = 0x80_0000;
const STACK_REGION_TOP: u64 = 0x100_0000;
const STACK_STRIDE: u64 = 0x1_0000;
const USER_STACK_PAGES: u64 = STACK_STRIDE / PAGE;
const PAGE: u64 = 4096;

static NEXT_STACK_SLOT: AtomicU64 = AtomicU64::new(0);

pub fn spawn(
    name: &'static str,
    bytes: &[u8],
    caps: Vec<(usize, Capability)>,
) -> Result<u64, &'static str> {
    let elf = Elf::parse(bytes).map_err(|_| "elf parse failed")?;
    for header in elf.program_headers.iter() {
        if header.p_type == PT_LOAD {
            load_segment(bytes, header)?;
        }
    }
    let stack_top = map_stack();
    Ok(task::spawn_user(name, elf.entry as usize, stack_top, caps))
}

fn load_segment(bytes: &[u8], header: &ProgramHeader) -> Result<(), &'static str> {
    let start = header.p_vaddr;
    let file_end = start + header.p_filesz;
    let mem_end = start + header.p_memsz;
    if start < USER_BASE || mem_end > USER_LIMIT {
        return Err("segment outside the user window");
    }
    let flags = segment_flags(header);
    let mut page = start & !0xfff;
    while page < mem_end {
        let frame = alloc_frame().ok_or("no frame for the user image")?;
        paging::zero_frame(frame);
        paging::map_user_page(page, frame, flags);
        let copy_start = page.max(start);
        let copy_end = (page + PAGE).min(file_end);
        if copy_end > copy_start {
            let offset = header.p_offset + (copy_start - start);
            let len = (copy_end - copy_start) as usize;
            let src = bytes
                .get(offset as usize..offset as usize + len)
                .ok_or("segment data outside the image")?;
            let dst = (paging::phys_to_virt(frame) + (copy_start - page) as usize) as *mut u8;
            unsafe {
                core::ptr::copy_nonoverlapping(src.as_ptr(), dst, len);
            }
        }
        page += PAGE;
    }
    Ok(())
}

fn segment_flags(header: &ProgramHeader) -> PageTableFlags {
    let mut flags = PageTableFlags::PRESENT
        | PageTableFlags::USER_ACCESSIBLE
        | PageTableFlags::WRITABLE
        | PageTableFlags::NO_EXECUTE;
    if header.p_flags & PF_W == 0 {
        flags.remove(PageTableFlags::WRITABLE);
    }
    if header.p_flags & PF_X != 0 {
        flags.remove(PageTableFlags::NO_EXECUTE);
    }
    flags
}

fn map_stack() -> usize {
    let slot = NEXT_STACK_SLOT.fetch_add(1, Ordering::Relaxed);
    let top = STACK_REGION_TOP - slot * STACK_STRIDE;
    let flags = PageTableFlags::PRESENT
        | PageTableFlags::WRITABLE
        | PageTableFlags::USER_ACCESSIBLE
        | PageTableFlags::NO_EXECUTE;
    for index in 0..USER_STACK_PAGES {
        let page = top - (index + 1) * PAGE;
        let frame = alloc_frame().expect("no frame for the user stack");
        paging::zero_frame(frame);
        paging::map_user_page(page, frame, flags);
    }
    top as usize
}
