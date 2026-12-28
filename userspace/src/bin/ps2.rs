#![no_std]
#![no_main]

use core::panic::PanicInfo;
use userspace::{console_line, sys_exit, sys_irq_bind, sys_port_in, sys_recv, sys_send};

const PORT_CAP: u64 = 0;
const IRQ_CAP: u64 = 1;
const EVENTS: u64 = 2;
const SHELL: u64 = 3;
const CONSOLE: u64 = 4;

const STATUS_PORT: u64 = 0x64;
const DATA_PORT: u64 = 0x60;
const OUTPUT_FULL: u64 = 1;
const DRAIN_LIMIT: usize = 16;

fn ascii(code: u8, shift: bool) -> Option<u8> {
    let (low, high) = match code {
        0x02..=0x0a => (b'1' + (code - 0x02), b'!' + (code - 0x02)),
        0x0b => (b'0', b')'),
        0x0c => (b'-', b'_'),
        0x0d => (b'=', b'+'),
        0x10..=0x19 => (b'q' + (code - 0x10), b'Q' + (code - 0x10)),
        0x1a => (b'[', b'{'),
        0x1b => (b']', b'}'),
        0x1e..=0x26 => (b'a' + (code - 0x1e), b'A' + (code - 0x1e)),
        0x27 => (b';', b':'),
        0x28 => (b'\'', b'"'),
        0x29 => (b'`', b'~'),
        0x2b => (b'\\', b'|'),
        0x2c..=0x32 => (b'z' + (code - 0x2c), b'Z' + (code - 0x2c)),
        0x33 => (b',', b'<'),
        0x34 => (b'.', b'>'),
        0x35 => (b'/', b'?'),
        _ => return None,
    };
    Some(if shift { high } else { low })
}

fn translate(code: u8, shift: &mut bool) -> Option<u8> {
    match code {
        0x2a | 0x36 => {
            *shift = true;
            None
        }
        0xaa | 0xb6 => {
            *shift = false;
            None
        }
        _ if code & 0x80 != 0 => None,
        0x1c => Some(b'\n'),
        0x0e => Some(0x08),
        0x39 => Some(b' '),
        _ => ascii(code, *shift),
    }
}

fn drain(shift: &mut bool) {
    let mut pending: [u8; DRAIN_LIMIT] = [0; DRAIN_LIMIT];
    let mut count = 0;
    loop {
        let Ok(status) = sys_port_in(PORT_CAP, STATUS_PORT, 1) else {
            return;
        };
        if status & OUTPUT_FULL == 0 || count == DRAIN_LIMIT {
            break;
        }
        let Ok(code) = sys_port_in(PORT_CAP, DATA_PORT, 1) else {
            return;
        };
        if let Some(char) = translate(code as u8, shift) {
            pending[count] = char;
            count += 1;
        }
    }
    for char in pending.iter().take(count) {
        sys_send(SHELL, [*char as u64, 0, 0, 0]);
    }
}

fn main() {
    let mut shift = false;
    if sys_irq_bind(IRQ_CAP, EVENTS).is_err() {
        console_line(CONSOLE, "[ps2] bind failed");
        return;
    }
    console_line(CONSOLE, "[ps2] listening");
    loop {
        if sys_recv(EVENTS).is_err() {
            return;
        }
        drain(&mut shift);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    main();
    sys_exit()
}

#[panic_handler]
fn on_panic(_: &PanicInfo) -> ! {
    sys_exit()
}
