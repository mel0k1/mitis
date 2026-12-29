use core::cell::UnsafeCell;
use spin::Once;
use x86_64::VirtAddr;
use x86_64::instructions::tables::{load_tss, sgdt};
use x86_64::registers::segmentation::{CS, DS, ES, FS, GS, SS, Segment};
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable, SegmentSelector};
use x86_64::structures::tss::TaskStateSegment;

const IST_SIZE: usize = 32 * 1024;

#[repr(C, align(16))]
struct IstStack {
    bytes: [u8; IST_SIZE],
}

static IST_STACK: IstStack = IstStack {
    bytes: [0; IST_SIZE],
};

struct TssCell(UnsafeCell<TaskStateSegment>);

unsafe impl Sync for TssCell {}

static TSS: TssCell = TssCell(UnsafeCell::new(TaskStateSegment::new()));
static GDT: Once<(GlobalDescriptorTable, Selectors)> = Once::new();

struct Selectors {
    code: SegmentSelector,
    data: SegmentSelector,
    tss: SegmentSelector,
    user_code: SegmentSelector,
    user_data: SegmentSelector,
}

fn tss_ref() -> &'static TaskStateSegment {
    unsafe { &*TSS.0.get() }
}

fn tss_mut() -> &'static mut TaskStateSegment {
    unsafe { &mut *TSS.0.get() }
}

pub fn kernel_code() -> u16 {
    GDT.get().expect("gdt was not initialized").1.code.0
}

pub fn kernel_data() -> u16 {
    GDT.get().expect("gdt was not initialized").1.data.0
}

pub fn user_code() -> u16 {
    GDT.get().expect("gdt was not initialized").1.user_code.0
}

pub fn user_data() -> u16 {
    GDT.get().expect("gdt was not initialized").1.user_data.0
}

pub fn set_privilege_stack(top: u64) {
    tss_mut().privilege_stack_table[0] = VirtAddr::new(top);
}

fn clear_tss_busy_bit(selector: SegmentSelector) {
    let pointer = sgdt();
    let base = pointer.base.as_u64();
    let offset = u64::from(u32::from(selector.0) & 0xf8);
    let descriptor = (base + offset) as *mut u64;
    unsafe {
        let raw = descriptor.read_volatile();
        descriptor.write_volatile(raw & !(1u64 << 41));
    }
}

pub fn init() {
    tss_mut().interrupt_stack_table[0] = VirtAddr::from_ptr(&IST_STACK) + IST_SIZE as u64;
    let (gdt, selectors) = GDT.call_once(|| {
        let mut table = GlobalDescriptorTable::new();
        let data = table.append(Descriptor::kernel_data_segment());
        let code = table.append(Descriptor::kernel_code_segment());
        let tss = table.append(Descriptor::tss_segment(tss_ref()));
        let user_data = table.append(Descriptor::user_data_segment());
        let user_code = table.append(Descriptor::user_code_segment());
        (
            table,
            Selectors {
                code,
                data,
                tss,
                user_code,
                user_data,
            },
        )
    });
    gdt.load();
    unsafe {
        CS::set_reg(selectors.code);
        DS::set_reg(selectors.data);
        ES::set_reg(selectors.data);
        FS::set_reg(selectors.data);
        GS::set_reg(selectors.data);
        SS::set_reg(selectors.data);
        clear_tss_busy_bit(selectors.tss);
        load_tss(selectors.tss);
    }
}
