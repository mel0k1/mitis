use crate::arch::{keyboard, pic, pit};
use spin::Once;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};

static IDT: Once<InterruptDescriptorTable> = Once::new();

extern "x86-interrupt" fn breakpoint_handler(_frame: InterruptStackFrame) {
    crate::println!("[idt] breakpoint caught");
}

extern "x86-interrupt" fn page_fault_handler(frame: InterruptStackFrame, code: PageFaultErrorCode) {
    crate::println!(
        "[idt] page fault at {:#x} code {:?}",
        frame.stack_pointer.as_u64(),
        code
    );
    crate::arch::cpu::halt();
}

extern "x86-interrupt" fn general_protection_handler(frame: InterruptStackFrame, code: u64) {
    crate::println!(
        "[idt] general protection fault at {:#x} code {}",
        frame.stack_pointer.as_u64(),
        code
    );
    crate::arch::cpu::halt();
}

extern "x86-interrupt" fn double_fault_handler(_frame: InterruptStackFrame, _code: u64) -> ! {
    crate::println!("[idt] double fault");
    crate::arch::cpu::halt();
}

extern "x86-interrupt" fn timer_handler(_frame: InterruptStackFrame) {
    pit::tick();
    pic::end_of_interrupt(0);
}

extern "x86-interrupt" fn keyboard_handler(_frame: InterruptStackFrame) {
    keyboard::on_irq();
    pic::end_of_interrupt(1);
}

pub fn init() {
    let idt = IDT.call_once(|| {
        let mut table = InterruptDescriptorTable::new();
        table.breakpoint.set_handler_fn(breakpoint_handler);
        table.page_fault.set_handler_fn(page_fault_handler);
        table
            .general_protection_fault
            .set_handler_fn(general_protection_handler);
        unsafe {
            table
                .double_fault
                .set_handler_fn(double_fault_handler)
                .set_stack_index(0);
        }
        table[0x20].set_handler_fn(timer_handler);
        table[0x21].set_handler_fn(keyboard_handler);
        table
    });
    unsafe { idt.load() };
}
