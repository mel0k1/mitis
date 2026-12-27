use crate::memory::paging;
use crate::println;
use linked_list_allocator::LockedHeap;

#[global_allocator]
static HEAP: LockedHeap = LockedHeap::empty();

pub fn init() {
    paging::map_heap();
    unsafe {
        HEAP.lock()
            .init(paging::HEAP_BASE as *mut u8, paging::HEAP_SIZE as usize);
    }
    println!(
        "[memory] heap {} MiB ready",
        paging::HEAP_SIZE / (1024 * 1024)
    );
}
