pub mod frame;
pub mod heap;
pub mod paging;

pub fn init() {
    frame::init();
    heap::init();
}
