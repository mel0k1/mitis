use core::fmt::{Arguments, Write};
use spin::Mutex;
use uart_16550::SerialPort;

struct Port(SerialPort);

unsafe impl Send for Port {}

static SERIAL: Mutex<Option<Port>> = Mutex::new(None);

pub fn init() {
    let mut port = unsafe { SerialPort::new(0x3f8) };
    port.init();
    SERIAL.lock().replace(Port(port));
}

pub fn write_str(text: &str) {
    let mut guard = SERIAL.lock();
    if let Some(port) = guard.as_mut() {
        let _ = port.0.write_str(text);
    }
}

pub fn write_fmt(args: Arguments) {
    let mut guard = SERIAL.lock();
    if let Some(port) = guard.as_mut() {
        let _ = port.0.write_fmt(args);
    }
}

pub fn panic_write(args: Arguments) {
    let mut guard = SERIAL.lock();
    if let Some(port) = guard.as_mut() {
        let _ = port.0.write_fmt(args);
        return;
    }
    drop(guard);
    let mut port = unsafe { SerialPort::new(0x3f8) };
    port.init();
    let _ = port.write_fmt(args);
}
