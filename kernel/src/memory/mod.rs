pub mod frame;
pub mod heap;
pub mod paging;

pub fn init() {
    frame::init();
    paging::init();
    heap::init();
    paging::self_test();
}
