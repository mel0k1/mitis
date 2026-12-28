use super::ivm::{self, IvError};
use crate::task;

pub const ERR_VM_RANGE: u64 = 20;
pub const ERR_VM_NO_SPACE: u64 = 21;
pub const ERR_VM_NO_FRAME: u64 = 22;
pub const ERR_VM_BAD_OP: u64 = 23;

pub fn init() {
    ivm::init();
    ivm::self_test();
}

fn arena_for_current() -> usize {
    task::current_id().unwrap_or(0) as usize % ivm::ARENA_COUNT
}

fn code_of(error: IvError) -> u64 {
    match error {
        IvError::Range | IvError::TooBig => ERR_VM_RANGE,
        IvError::NoSpace => ERR_VM_NO_SPACE,
        IvError::NoFrame => ERR_VM_NO_FRAME,
    }
}

pub fn sys_map(pages: u64) -> Result<u64, u64> {
    ivm::alloc_in(Some(arena_for_current()), pages).map_err(code_of)
}

pub fn sys_unmap(addr: u64, pages: u64) -> Result<(), u64> {
    ivm::unmap(addr, pages).map_err(code_of)
}

pub fn sys_query(addr: u64) -> Result<u64, u64> {
    ivm::query(addr)
        .map(|(start, _, _)| start)
        .ok_or(ERR_VM_BAD_OP)
}
