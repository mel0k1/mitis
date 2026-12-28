use crate::arch::trap::{KEYBOARD_VECTOR, SYS_VECTOR, TIMER_VECTOR, YIELD_VECTOR};
use spin::Once;
use x86_64::PrivilegeLevel;
use x86_64::VirtAddr;
use x86_64::structures::idt::InterruptDescriptorTable;

static IDT: Once<InterruptDescriptorTable> = Once::new();

unsafe extern "C" {
    fn trap_timer();
    fn trap_keyboard();
    fn trap_yield();
    fn trap_syscall();
    fn trap_invalid_opcode();
    fn trap_general_protection();
    fn trap_page_fault();
}

extern "x86-interrupt" fn breakpoint_handler(_frame: x86_64::structures::idt::InterruptStackFrame) {
    crate::println!("[idt] breakpoint caught");
}

extern "x86-interrupt" fn double_fault_handler(
    _frame: x86_64::structures::idt::InterruptStackFrame,
    _code: u64,
) -> ! {
    crate::println!("[idt] double fault");
    crate::arch::cpu::halt();
}

pub fn init() {
    let idt = IDT.call_once(|| {
        let mut table = InterruptDescriptorTable::new();
        table.breakpoint.set_handler_fn(breakpoint_handler);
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
            table.invalid_opcode.set_handler_addr(VirtAddr::new(
                trap_invalid_opcode as *const () as usize as u64,
            ));
            table
                .general_protection_fault
                .set_handler_addr(VirtAddr::new(
                    trap_general_protection as *const () as usize as u64,
                ));
            table
                .page_fault
                .set_handler_addr(VirtAddr::new(trap_page_fault as *const () as usize as u64));
        }
        table
    });
    idt.load();
}
