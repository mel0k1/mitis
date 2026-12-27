use crate::arch::cpu::in8;
use spin::Mutex;

const DATA_PORT: u16 = 0x60;
const QUEUE_SIZE: usize = 256;

struct Keyboard {
    shift: bool,
    read: usize,
    write: usize,
    chars: [u8; QUEUE_SIZE],
}

impl Keyboard {
    const EMPTY: Keyboard = Keyboard {
        shift: false,
        read: 0,
        write: 0,
        chars: [0; QUEUE_SIZE],
    };

    fn push(&mut self, byte: u8) {
        let next = (self.write + 1) % QUEUE_SIZE;
        if next != self.read {
            self.chars[self.write] = byte;
            self.write = next;
        }
    }

    fn pop(&mut self) -> Option<u8> {
        if self.read == self.write {
            return None;
        }
        let byte = self.chars[self.read];
        self.read = (self.read + 1) % QUEUE_SIZE;
        Some(byte)
    }
}

static KEYBOARD: Mutex<Keyboard> = Mutex::new(Keyboard::EMPTY);

pub fn on_irq() {
    let code = in8(DATA_PORT);
    let mut keyboard = KEYBOARD.lock();
    if let Some(char) = translate(code, &mut keyboard.shift) {
        keyboard.push(char);
    }
}

pub fn read_char() -> Option<u8> {
    KEYBOARD.lock().pop()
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
