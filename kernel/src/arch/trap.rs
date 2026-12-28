use crate::arch::{cpu, pic};
use crate::println;
use crate::task;

pub const TIMER_VECTOR: u8 = 0x20;
pub const KEYBOARD_VECTOR: u8 = 0x21;
pub const YIELD_VECTOR: u8 = 0x81;
pub const SYS_VECTOR: u8 = 0x80;
pub const INVALID_OPCODE_VECTOR: u8 = 0x06;
pub const GP_FAULT_VECTOR: u8 = 0x0d;
pub const PAGE_FAULT_VECTOR: u8 = 0x0e;

pub const FRAME_RAX: usize = 14;
pub const FRAME_RDI: usize = 9;
pub const FRAME_RSI: usize = 10;
pub const FRAME_RDX: usize = 11;
pub const FRAME_RCX: usize = 12;
pub const FRAME_R8: usize = 7;
pub const FRAME_MESSAGE: [usize; 4] = [10, 11, 12, 7];

const TIMER_CODE: u64 = TIMER_VECTOR as u64;
const KEYBOARD_CODE: u64 = KEYBOARD_VECTOR as u64;
const YIELD_CODE: u64 = YIELD_VECTOR as u64;
const SYS_CODE: u64 = SYS_VECTOR as u64;
const INVALID_OPCODE_CODE: u64 = INVALID_OPCODE_VECTOR as u64;
const GP_FAULT_CODE: u64 = GP_FAULT_VECTOR as u64;
const PAGE_FAULT_CODE: u64 = PAGE_FAULT_VECTOR as u64;

#[repr(C)]
struct Frame {
    r15: u64,
    r14: u64,
    r13: u64,
    r12: u64,
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rbp: u64,
    rdi: u64,
    rsi: u64,
    rdx: u64,
    rcx: u64,
    rbx: u64,
    rax: u64,
    vector: u64,
    error: u64,
    rip: u64,
    cs: u64,
    rflags: u64,
    rsp: u64,
    ss: u64,
}

core::arch::global_asm!(
    ".section .text.trap, \"ax\"",
    ".p2align 4",
    ".globl trap_timer",
    "trap_timer:",
    "    push 0",
    "    push {timer_vector}",
    "    jmp trap_common",
    ".p2align 4",
    ".globl trap_keyboard",
    "trap_keyboard:",
    "    push 0",
    "    push {keyboard_vector}",
    "    jmp trap_common",
    ".p2align 4",
    ".globl trap_yield",
    "trap_yield:",
    "    push 0",
    "    push {yield_vector}",
    "    jmp trap_common",
    ".p2align 4",
    ".globl trap_syscall",
    "trap_syscall:",
    "    push 0",
    "    push {syscall_vector}",
    "    jmp trap_common",
    ".p2align 4",
    ".globl trap_invalid_opcode",
    "trap_invalid_opcode:",
    "    push 0",
    "    push {invalid_opcode_vector}",
    "    jmp trap_common",
    ".p2align 4",
    ".globl trap_general_protection",
    "trap_general_protection:",
    "    push {gp_fault_vector}",
    "    jmp trap_common",
    ".p2align 4",
    ".globl trap_page_fault",
    "trap_page_fault:",
    "    push {page_fault_vector}",
    "    jmp trap_common",
    ".p2align 4",
    "trap_common:",
    "    push rax",
    "    push rbx",
    "    push rcx",
    "    push rdx",
    "    push rsi",
    "    push rdi",
    "    push rbp",
    "    push r8",
    "    push r9",
    "    push r10",
    "    push r11",
    "    push r12",
    "    push r13",
    "    push r14",
    "    push r15",
    "    mov rdi, rsp",
    "    and rsp, -16",
    "    call dispatch",
    "    mov rsp, rax",
    "    pop r15",
    "    pop r14",
    "    pop r13",
    "    pop r12",
    "    pop r11",
    "    pop r10",
    "    pop r9",
    "    pop r8",
    "    pop rbp",
    "    pop rdi",
    "    pop rsi",
    "    pop rdx",
    "    pop rcx",
    "    pop rbx",
    "    pop rax",
    "    add rsp, 16",
    "    iretq",
    ".p2align 4",
    ".globl enter_task",
    "enter_task:",
    "    mov rsp, rdi",
    "    pop r15",
    "    pop r14",
    "    pop r13",
    "    pop r12",
    "    pop r11",
    "    pop r10",
    "    pop r9",
    "    pop r8",
    "    pop rbp",
    "    pop rdi",
    "    pop rsi",
    "    pop rdx",
    "    pop rcx",
    "    pop rbx",
    "    pop rax",
    "    add rsp, 16",
    "    iretq",
    timer_vector = const TIMER_VECTOR,
    keyboard_vector = const KEYBOARD_VECTOR,
    yield_vector = const YIELD_VECTOR,
    syscall_vector = const SYS_VECTOR,
    invalid_opcode_vector = const INVALID_OPCODE_VECTOR,
    gp_fault_vector = const GP_FAULT_VECTOR,
    page_fault_vector = const PAGE_FAULT_VECTOR,
);

unsafe extern "C" {
    fn enter_task(frame: usize) -> !;
}

#[unsafe(no_mangle)]
extern "C" fn dispatch(frame_ptr: *mut Frame) -> usize {
    let frame = unsafe { &mut *frame_ptr };
    match frame.vector {
        TIMER_CODE => {
            pic::end_of_interrupt(0);
            task::tick(frame_ptr as usize)
        }
        KEYBOARD_CODE => {
            pic::end_of_interrupt(1);
            crate::dev::notify(1);
            frame_ptr as usize
        }
        YIELD_CODE => task::switch(frame_ptr as usize),
        SYS_CODE => task::syscall(frame_ptr as usize),
        INVALID_OPCODE_CODE => kill(frame, "invalid opcode", frame_ptr as usize),
        GP_FAULT_CODE => kill(frame, "general protection", frame_ptr as usize),
        PAGE_FAULT_CODE => kill(frame, "page fault", frame_ptr as usize),
        other => {
            println!("[trap] unexpected vector {:#x} at {:#x}", other, frame.rip);
            cpu::halt()
        }
    }
}

fn kill(frame: &mut Frame, kind: &str, frame_ptr: usize) -> usize {
    if frame.cs & 3 == 3 {
        println!(
            "[fault] {} at {:#x} error {:#x}",
            kind, frame.rip, frame.error
        );
        task::kill_current(frame_ptr)
    } else {
        println!("[fault] kernel {} at {:#x}", kind, frame.rip);
        cpu::halt()
    }
}

#[used]
static KEEP_DISPATCH: extern "C" fn(*mut Frame) -> usize = dispatch;

pub fn enter(frame: usize) -> ! {
    unsafe { enter_task(frame) }
}
