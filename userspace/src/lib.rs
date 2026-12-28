#![no_std]

use core::arch::asm;

pub const SYS_EXIT: u64 = 0;
pub const SYS_SEND: u64 = 1;
pub const SYS_RECV: u64 = 2;
pub const SYS_PORT_IN: u64 = 3;
pub const SYS_PORT_OUT: u64 = 4;
pub const SYS_IRQ_BIND: u64 = 5;
pub const SYS_DEV_MAP: u64 = 6;
pub const SYS_DMA_ALLOC: u64 = 7;
pub const SYS_XNEW: u64 = 8;
pub const SYS_XWRITE: u64 = 9;
pub const SYS_XREAD: u64 = 10;
pub const SYS_XFREE: u64 = 11;
pub const SYS_XSEND: u64 = 12;
pub const SYS_VM_MAP: u64 = 13;
pub const SYS_VM_UNMAP: u64 = 14;
pub const SYS_VM_QUERY: u64 = 15;

const OK: u64 = 0;
pub const VM_PAGE: u64 = 4096;
pub const VM_BALL: u64 = 0x0100_0000;

pub fn sys_exit() -> ! {
    unsafe {
        asm!("int 0x80", in("rax") SYS_EXIT, options(noreturn));
    }
}

pub fn sys_send(slot: u64, message: [u64; 4]) -> u64 {
    let code;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_SEND => code,
            in("rdi") slot,
            in("rsi") message[0],
            in("rdx") message[1],
            in("rcx") message[2],
            in("r8") message[3],
        );
    }
    code
}

pub fn sys_recv(slot: u64) -> Result<[u64; 4], u64> {
    let code;
    let (m0, m1, m2, m3);
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_RECV => code,
            in("rdi") slot,
            lateout("rsi") m0,
            lateout("rdx") m1,
            lateout("rcx") m2,
            lateout("r8") m3,
        );
    }
    if code == OK {
        Ok([m0, m1, m2, m3])
    } else {
        Err(code)
    }
}

pub fn sys_port_in(slot: u64, port: u64, width: u64) -> Result<u64, u64> {
    let code;
    let value;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_PORT_IN => code,
            in("rdi") slot,
            in("rsi") port,
            in("rdx") width,
            lateout("rsi") value,
        );
    }
    if code == OK { Ok(value) } else { Err(code) }
}

pub fn sys_port_out(slot: u64, port: u64, width: u64, value: u64) -> Result<(), u64> {
    let code;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_PORT_OUT => code,
            in("rdi") slot,
            in("rsi") port,
            in("rdx") width,
            in("rcx") value,
        );
    }
    if code == OK { Ok(()) } else { Err(code) }
}

pub fn sys_irq_bind(irq_slot: u64, endpoint_slot: u64) -> Result<(), u64> {
    let code;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_IRQ_BIND => code,
            in("rdi") irq_slot,
            in("rsi") endpoint_slot,
        );
    }
    if code == OK { Ok(()) } else { Err(code) }
}

pub fn sys_dev_map(device_slot: u64, bar: u64) -> Result<(u64, u64), u64> {
    let code;
    let (va, size);
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_DEV_MAP => code,
            in("rdi") device_slot,
            in("rsi") bar,
            lateout("rsi") va,
            lateout("rdx") size,
        );
    }
    if code == OK {
        Ok((va, size))
    } else {
        Err(code)
    }
}

pub fn sys_dma_alloc(device_slot: u64, pages: u64) -> Result<(u64, u64), u64> {
    let code;
    let (va, phys);
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_DMA_ALLOC => code,
            in("rdi") device_slot,
            in("rsi") pages,
            lateout("rsi") va,
            lateout("rdx") phys,
        );
    }
    if code == OK {
        Ok((va, phys))
    } else {
        Err(code)
    }
}

pub fn console_line(slot: u64, text: &str) {
    let bytes = text.as_bytes();
    let len = bytes.len().min(31);
    let mut message = [0u64; 4];
    for index in 0..len {
        message[index / 8] |= u64::from(bytes[index]) << ((index % 8) * 8);
    }
    let _ = sys_send(slot, message);
}

pub fn sys_vm_map(pages: u64) -> Result<u64, u64> {
    let code;
    let addr;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_VM_MAP => code,
            in("rdi") pages,
            lateout("rsi") addr,
        );
    }
    if code == OK { Ok(addr) } else { Err(code) }
}

pub fn sys_vm_unmap(addr: u64, pages: u64) -> Result<(), u64> {
    let code;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_VM_UNMAP => code,
            in("rdi") addr,
            in("rsi") pages,
        );
    }
    if code == OK { Ok(()) } else { Err(code) }
}

pub fn sys_vm_query(addr: u64) -> Result<u64, u64> {
    let code;
    let start;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_VM_QUERY => code,
            in("rdi") addr,
            lateout("rsi") start,
        );
    }
    if code == OK { Ok(start) } else { Err(code) }
}

fn pause(count: u64) {
    let mut left = count;
    while left != 0 {
        core::hint::spin_loop();
        unsafe {
            core::ptr::write_volatile(&mut left, left - 1);
        }
    }
}

pub fn vm_stress(tag: &str, console: u64) {
    const ROUNDS: u64 = 8;
    const PAGES: u64 = 8;
    const SPINS: u64 = 20_000;
    const PATTERN: u64 = 0x5241_4D50_4D37;
    for round in 1..=ROUNDS {
        let Ok(addr) = sys_vm_map(PAGES) else {
            console_line(console, "map failed");
            return;
        };
        if addr == 0 || addr % VM_PAGE != 0 {
            console_line(console, "map misaligned");
            return;
        }
        for page in 0..PAGES {
            let word = PATTERN + round + page;
            unsafe {
                ((addr + page * VM_PAGE) as *mut u64).write_volatile(word);
            }
        }
        for page in 0..PAGES {
            let word = unsafe { ((addr + page * VM_PAGE) as *const u64).read_volatile() };
            if word != PATTERN + round + page {
                console_line(console, "page corrupt");
                return;
            }
        }
        match sys_vm_query(addr) {
            Ok(start) if start == addr => {}
            _ => {
                console_line(console, "query failed");
                return;
            }
        }
        if sys_vm_unmap(addr, PAGES).is_err() {
            console_line(console, "unmap failed");
            return;
        }
        if sys_vm_query(addr).is_ok() {
            console_line(console, "query stale");
            return;
        }
        pause(SPINS);
    }
    if sys_vm_query(VM_BALL).is_err() {
        console_line(console, "ball query failed");
        return;
    }
    if tag == "vma" {
        console_line(console, "vma arena ok");
    } else {
        console_line(console, "vmb arena ok");
    }
}

pub fn sys_xnew(size: u64) -> Result<u64, u64> {
    let code;
    let handle;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_XNEW => code,
            in("rdi") size,
            lateout("rsi") handle,
        );
    }
    if code == OK { Ok(handle) } else { Err(code) }
}

pub fn sys_xwrite(handle: u64, src: u64, len: u64) -> Result<(), u64> {
    let code;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_XWRITE => code,
            in("rdi") handle,
            in("rsi") src,
            in("rdx") len,
        );
    }
    if code == OK { Ok(()) } else { Err(code) }
}

pub fn sys_xread(handle: u64, dst: u64, len: u64) -> Result<(), u64> {
    let code;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_XREAD => code,
            in("rdi") handle,
            in("rsi") dst,
            in("rdx") len,
        );
    }
    if code == OK { Ok(()) } else { Err(code) }
}

pub fn sys_xfree(handle: u64) -> Result<(), u64> {
    let code;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_XFREE => code,
            in("rdi") handle,
        );
    }
    if code == OK { Ok(()) } else { Err(code) }
}

pub fn sys_xsend(slot: u64, handle: u64, w0: u64, w2: u64, w3: u64) -> u64 {
    let code;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") SYS_XSEND => code,
            in("rdi") slot,
            in("rsi") handle,
            in("rdx") w0,
            in("rcx") w2,
            in("r8") w3,
        );
    }
    code
}

pub fn mmio_read32(addr: u64) -> u32 {
    unsafe { (addr as usize as *const u32).read_volatile() }
}

pub fn mmio_write32(addr: u64, value: u32) {
    unsafe { (addr as usize as *mut u32).write_volatile(value) }
}

pub fn mmio_read64(addr: u64) -> u64 {
    unsafe { (addr as usize as *const u64).read_volatile() }
}

pub fn mmio_write64(addr: u64, value: u64) {
    unsafe { (addr as usize as *mut u64).write_volatile(value) }
}

pub fn dma_read(va: u64, len: usize) -> &'static [u8] {
    unsafe { core::slice::from_raw_parts(va as usize as *const u8, len) }
}

pub fn dma_read_u64(va: u64, index: usize) -> u64 {
    unsafe { (va as usize as *const u64).add(index).read_volatile() }
}

pub fn dma_write_u64(va: u64, index: usize, value: u64) {
    unsafe { (va as usize as *mut u64).add(index).write_volatile(value) }
}
