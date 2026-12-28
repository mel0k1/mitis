#![no_std]
#![no_main]

use core::panic::PanicInfo;
use userspace::{console_line, sys_exit, sys_port_in, sys_port_out, sys_recv, sys_send};

const CMD_CAP: u64 = 0;
const CTRL_CAP: u64 = 1;
const SVC: u64 = 2;
const CONSOLE: u64 = 3;

const DATA_PORT: u64 = 0x1f0;
const COUNT_PORT: u64 = 0x1f2;
const LBA_LOW: u64 = 0x1f3;
const LBA_MID: u64 = 0x1f4;
const LBA_HIGH: u64 = 0x1f5;
const DRIVE_PORT: u64 = 0x1f6;
const STATUS_PORT: u64 = 0x1f7;
const CONTROL_PORT: u64 = 0x3f6;

const IDENTIFY: u64 = 0xec;
const READ_SECTORS: u64 = 0x20;
const DRIVE_LBA: u64 = 0xe0;
const NIEN: u64 = 0x02;

const BSY: u64 = 0x80;
const DRQ: u64 = 0x08;
const ERR: u64 = 0x01;
const SPINS: u64 = 5_000_000;
const ERR_NO_RESULT: u64 = 1;
const ERR_STATUS: u64 = 2;

fn out8(port: u64, value: u64) -> Result<(), u64> {
    sys_port_out(CMD_CAP, port, 1, value)
}

fn control_out8(port: u64, value: u64) -> Result<(), u64> {
    sys_port_out(CTRL_CAP, port, 1, value)
}

fn in8(port: u64) -> Result<u8, u64> {
    sys_port_in(CMD_CAP, port, 1).map(|value| value as u8)
}

fn in16(port: u64) -> Result<u16, u64> {
    sys_port_in(CMD_CAP, port, 2).map(|value| value as u16)
}

fn wait_ready(spins: u64) -> Result<u8, u64> {
    for _ in 0..spins {
        let value = in8(STATUS_PORT)?;
        if value as u64 & BSY == 0 {
            return Ok(value);
        }
    }
    Err(ERR_NO_RESULT)
}

fn wait_drq(spins: u64) -> Result<u8, u64> {
    for _ in 0..spins {
        let value = in8(STATUS_PORT)?;
        if value as u64 & ERR != 0 {
            return Err(ERR_STATUS);
        }
        if value as u64 & BSY == 0 && value as u64 & DRQ == DRQ {
            return Ok(value);
        }
    }
    Err(ERR_NO_RESULT)
}

fn read_sector(lba: u64, buffer: &mut [u16; 256]) -> Result<(), u64> {
    wait_ready(SPINS)?;
    out8(COUNT_PORT, 1)?;
    out8(LBA_LOW, lba & 0xff)?;
    out8(LBA_MID, (lba >> 8) & 0xff)?;
    out8(LBA_HIGH, (lba >> 16) & 0xff)?;
    out8(DRIVE_PORT, DRIVE_LBA | ((lba >> 24) & 0x0f))?;
    out8(STATUS_PORT, READ_SECTORS)?;
    wait_drq(SPINS)?;
    for word in buffer.iter_mut() {
        *word = in16(DATA_PORT)?;
    }
    Ok(())
}

fn text_of(buffer: &[u16; 256]) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    for (index, slot) in bytes.iter_mut().enumerate() {
        *slot = if index % 2 == 0 {
            (buffer[index / 2] & 0xff) as u8
        } else {
            (buffer[index / 2] >> 8) as u8
        };
    }
    bytes
}

fn main() {
    if control_out8(CONTROL_PORT, NIEN).is_err() {
        console_line(CONSOLE, "[ata] control port denied");
        return;
    }
    if wait_ready(SPINS).is_err() {
        console_line(CONSOLE, "[ata] controller stuck");
        return;
    }
    if out8(DRIVE_PORT, DRIVE_LBA).is_err() || out8(STATUS_PORT, IDENTIFY).is_err() {
        console_line(CONSOLE, "[ata] command port denied");
        return;
    }
    match wait_ready(SPINS) {
        Ok(status) if status as u64 & DRQ == DRQ => {}
        Ok(_) => {
            console_line(CONSOLE, "[ata] identify failed");
            return;
        }
        Err(_) => {
            console_line(CONSOLE, "[ata] no drive");
            return;
        }
    }
    let mut identify = [0u16; 256];
    for word in identify.iter_mut() {
        match in16(DATA_PORT) {
            Ok(value) => *word = value,
            Err(_) => {
                console_line(CONSOLE, "[ata] identify read failed");
                return;
            }
        }
    }
    let mut sector = [0u16; 256];
    if read_sector(0, &mut sector).is_err() {
        console_line(CONSOLE, "[ata] read failed");
        return;
    }
    let bytes = text_of(&sector);
    console_line(
        CONSOLE,
        core::str::from_utf8(&bytes).unwrap_or("[ata] non-ascii"),
    );
    loop {
        match sys_recv(SVC) {
            Ok(_) => {
                if sys_send(SVC, [0, 0, 0, 0]) != 0 {
                    return;
                }
            }
            Err(_) => return,
        }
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
