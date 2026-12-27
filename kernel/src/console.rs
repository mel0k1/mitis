use crate::arch::serial;
use crate::boot::info;
use crate::font::FONT_ASCII;
use core::fmt::{Arguments, Write};
use core::panic::PanicInfo;
use spin::Mutex;
use x86_64::instructions::interrupts::without_interrupts;

const GLYPH_W: usize = 8;
const GLYPH_H: usize = 8;
const SCALE: usize = 2;
const CELL_W: usize = GLYPH_W * SCALE;
const CELL_H: usize = GLYPH_H * SCALE;

const FG: (u8, u8, u8) = (0xe8, 0xe4, 0xe0);
const BG: (u8, u8, u8) = (0x1a, 0x1a, 0x1a);

struct Console {
    buf: &'static mut [u32],
    stride: usize,
    height_px: usize,
    cols: usize,
    rows: usize,
    red_size: u8,
    red_shift: u8,
    green_size: u8,
    green_shift: u8,
    blue_size: u8,
    blue_shift: u8,
    fg: u32,
    bg: u32,
    col: usize,
    row: usize,
}

impl Console {
    fn channel(&self, value: u8, size: u8, shift: u8) -> u32 {
        if size == 0 || size > 8 {
            return 0;
        }
        ((value as u32 >> (8 - size)) & ((1u32 << size) - 1)) << shift
    }

    fn color(&self, rgb: (u8, u8, u8)) -> u32 {
        self.channel(rgb.0, self.red_size, self.red_shift)
            | self.channel(rgb.1, self.green_size, self.green_shift)
            | self.channel(rgb.2, self.blue_size, self.blue_shift)
    }

    fn put(&mut self, x: usize, y: usize, color: u32) {
        let index = y * self.stride + x;
        if index < self.buf.len() {
            let pixel = self.buf.as_mut_ptr().wrapping_add(index);
            unsafe {
                core::ptr::write_volatile(pixel, color);
            }
        }
    }

    fn draw_char(&mut self, byte: u8) {
        let glyph = FONT_ASCII[(byte as usize).saturating_sub(32).min(FONT_ASCII.len() - 1)];
        let x0 = self.col * CELL_W;
        let y0 = self.row * CELL_H;
        for (gy, bits) in glyph.iter().enumerate() {
            for gx in 0..GLYPH_W {
                let lit = bits & (0x80 >> gx) != 0;
                let color = if lit { self.fg } else { self.bg };
                for sy in 0..SCALE {
                    for sx in 0..SCALE {
                        self.put(x0 + gx * SCALE + sx, y0 + gy * SCALE + sy, color);
                    }
                }
            }
        }
    }

    fn newline(&mut self) {
        self.col = 0;
        self.row += 1;
        if self.row == self.rows {
            self.scroll();
            self.row = self.rows - 1;
        }
    }

    fn scroll(&mut self) {
        let shift = CELL_H * self.stride;
        let tail = self.height_px * self.stride;
        self.buf.copy_within(shift..tail, 0);
        let clear_start = (self.rows - 1) * CELL_H * self.stride;
        for index in clear_start..tail {
            let pixel = self.buf.as_mut_ptr().wrapping_add(index);
            unsafe {
                core::ptr::write_volatile(pixel, self.bg);
            }
        }
    }

    fn fill(&mut self) {
        for index in 0..self.buf.len() {
            let pixel = self.buf.as_mut_ptr().wrapping_add(index);
            unsafe {
                core::ptr::write_volatile(pixel, self.bg);
            }
        }
    }

    fn write_byte(&mut self, byte: u8) {
        match byte {
            b'\n' => self.newline(),
            b'\r' => self.col = 0,
            0x08 => {
                if self.col > 0 {
                    self.col -= 1;
                    self.draw_char(b' ');
                }
            }
            0x20..=0x7e => {
                self.draw_char(byte);
                self.col += 1;
                if self.col == self.cols {
                    self.newline();
                }
            }
            _ => {}
        }
    }
}

impl Write for Console {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for byte in text.bytes() {
            self.write_byte(byte);
        }
        Ok(())
    }
}

static CONSOLE: Mutex<Option<Console>> = Mutex::new(None);

pub fn init() {
    let fb = match &info().framebuffer {
        Some(fb) if fb.bpp == 32 => fb,
        Some(_) => {
            serial::write_str("[console] framebuffer is not 32 bpp, screen output disabled\n");
            return;
        }
        None => {
            serial::write_str("[console] no framebuffer, screen output disabled\n");
            return;
        }
    };
    let buf =
        unsafe { core::slice::from_raw_parts_mut(fb.addr as *mut u32, fb.pitch * fb.height / 4) };
    let mut console = Console {
        buf,
        stride: fb.pitch / 4,
        height_px: fb.height,
        cols: fb.width / CELL_W,
        rows: fb.height / CELL_H,
        red_size: fb.red_size,
        red_shift: fb.red_shift,
        green_size: fb.green_size,
        green_shift: fb.green_shift,
        blue_size: fb.blue_size,
        blue_shift: fb.blue_shift,
        fg: 0,
        bg: 0,
        col: 0,
        row: 0,
    };
    console.fg = console.color(FG);
    console.bg = console.color(BG);
    console.fill();
    CONSOLE.lock().replace(console);
}

pub fn write_fmt(args: Arguments) {
    serial::write_fmt(args);
    without_interrupts(|| {
        let mut guard = CONSOLE.lock();
        if let Some(console) = guard.as_mut() {
            let _ = console.write_fmt(args);
        }
    });
}

pub fn clear() {
    without_interrupts(|| {
        let mut guard = CONSOLE.lock();
        if let Some(console) = guard.as_mut() {
            console.fill();
            console.col = 0;
            console.row = 0;
        }
    });
}

pub fn panic_log(info: &PanicInfo) {
    serial::panic_write(format_args!("\npanic: {}\n", info));
    let mut guard = CONSOLE.try_lock();
    if let Some(console) = guard.as_mut().and_then(|slot| slot.as_mut()) {
        let _ = console.write_fmt(format_args!("\npanic: {}\n", info));
    }
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::console::write_fmt(core::format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! println {
    () => {
        $crate::console::write_fmt(core::format_args!("\n"))
    };
    ($($arg:tt)*) => {{
        $crate::print!($($arg)*);
        $crate::print!("\n");
    }};
}
