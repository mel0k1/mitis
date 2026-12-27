use crate::arch::trap::{KEYBOARD_VECTOR, SYS_VECTOR, TIMER_VECTOR, YIELD_VECTOR};
use spin::Once;
use x86_64::PrivilegeLevel;
use x86_64::VirtAddr;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};

static IDT: Once<InterruptDescriptorTable> = Once::new();

unsafe extern "C" {
    fn trap_timer();
    fn trap_keyboard();
    fn trap_yield();
    fn trap_syscall();
}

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
            table[TIMER_VECTOR]
                .set_handler_addr(VirtAddr::new(trap_timer as *const () as usize as u64));
            table[KEYBOARD_VECTOR]
                .set_handler_addr(VirtAddr::new(trap_keyboard as *const () as usize as u64));
            table[YIELD_VECTOR]
                .set_handler_addr(VirtAddr::new(trap_yield as *const () as usize as u64))
                .set_privilege_level(PrivilegeLevel::Ring3);
            table[SYS_VECTOR]
                .set_handler_addr(VirtAddr::new(trap_syscall as *const () as usize as u64))
                .set_privilege_level(PrivilegeLevel::Ring3);
        }
        table
    });
    idt.load();
}
