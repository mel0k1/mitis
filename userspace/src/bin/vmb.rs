#![no_std]
#![no_main]

use core::panic::PanicInfo;
use userspace::{sys_exit, vm_stress};

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    vm_stress("vmb", 0);
    sys_exit()
}

#[panic_handler]
fn on_panic(_: &PanicInfo) -> ! {
    sys_exit()
}
