#![no_std]
#![no_main]

use core::panic::PanicInfo;
use userspace::{console_line, dma_read, sys_exit, sys_recv, sys_send};

const SVC: u64 = 0;
const CONSOLE: u64 = 1;

const OP_READ: u64 = 1;

fn read_lba(lba: u64) -> Result<&'static [u8], ()> {
    if sys_send(SVC, [OP_READ, lba, 0, 0]) != 0 {
        return Err(());
    }
    let Ok(reply) = sys_recv(SVC) else {
        return Err(());
    };
    if reply[0] != 0 {
        return Err(());
    }
    Ok(dma_read(reply[1], 16))
}

fn main() {
    let Ok(first) = read_lba(0) else {
        console_line(CONSOLE, "[blktest] read 0 failed");
        return;
    };
    console_line(
        CONSOLE,
        core::str::from_utf8(first).unwrap_or("[blktest] non-ascii"),
    );
    let Ok(second) = read_lba(1) else {
        console_line(CONSOLE, "[blktest] read 1 failed");
        return;
    };
    if second.iter().all(|byte| *byte == 0) {
        console_line(CONSOLE, "[blktest] lba1 zero");
    } else {
        console_line(CONSOLE, "[blktest] lba1 nonzero");
    }
    console_line(CONSOLE, "[blktest] nvme ok");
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
