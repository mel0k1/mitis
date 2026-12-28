pub mod frame;
pub mod heap;
pub mod ivm;
pub mod paging;
pub mod space;

pub fn init() {
    frame::init();
    paging::init();
    heap::init();
    paging::self_test();
    space::init();
}
