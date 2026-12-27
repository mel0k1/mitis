use spin::Once;
use x86_64::VirtAddr;
use x86_64::instructions::tables::load_tss;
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

static TSS: Once<TaskStateSegment> = Once::new();
static GDT: Once<(GlobalDescriptorTable, Selectors)> = Once::new();

struct Selectors {
    code: SegmentSelector,
    data: SegmentSelector,
    tss: SegmentSelector,
}

pub fn kernel_code() -> u16 {
    GDT.get().expect("gdt was not initialized").1.code.0
}

pub fn kernel_data() -> u16 {
    GDT.get().expect("gdt was not initialized").1.data.0
}

pub fn init() {
    let tss = TSS.call_once(|| {
        let mut tss = TaskStateSegment::new();
        tss.interrupt_stack_table[0] = VirtAddr::from_ptr(&IST_STACK) + IST_SIZE as u64;
        tss
    });
    let (gdt, selectors) = GDT.call_once(|| {
        let mut table = GlobalDescriptorTable::new();
        let data = table.append(Descriptor::kernel_data_segment());
        let code = table.append(Descriptor::kernel_code_segment());
        let tss_selector = table.append(Descriptor::tss_segment(tss));
        (
            table,
            Selectors {
                code,
                data,
                tss: tss_selector,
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
        load_tss(selectors.tss);
    }
}
