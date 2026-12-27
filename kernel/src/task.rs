extern crate alloc;

use crate::arch::gdt;
use crate::arch::trap;
use crate::println;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::arch::asm;
use spin::Mutex;
use x86_64::instructions::interrupts::without_interrupts;

const PRIORITY_LEVELS: usize = 2;
const SLICE_TICKS: u64 = 5;
const STACK_SIZE: usize = 64 * 1024;
const FRAME_QWORDS: usize = 21;
const FRAME_SIZE: usize = FRAME_QWORDS * 8;
const INITIAL_RFLAGS: u64 = 0x202;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    High = 0,
    Normal = 1,
}

impl Priority {
    pub fn name(self) -> &'static str {
        match self {
            Priority::High => "high",
            Priority::Normal => "normal",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    Running,
    Finished,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Running => "running",
            State::Finished => "finished",
        }
    }
}

pub struct Task {
    pub id: u64,
    pub name: &'static str,
    pub priority: Priority,
    pub state: State,
    frame: usize,
    entry: fn(),
    #[allow(dead_code)]
    stack: Vec<u8>,
    slice_used: u64,
    used_ticks: u64,
}

pub struct TaskInfo {
    pub id: u64,
    pub name: &'static str,
    pub priority: Priority,
    pub state: State,
    pub cpu_ms: u64,
}

struct Scheduler {
    current: Option<Task>,
    ready: [VecDeque<Task>; PRIORITY_LEVELS],
    next_id: u64,
}

impl Scheduler {
    const EMPTY: Scheduler = Scheduler {
        current: None,
        ready: [VecDeque::new(), VecDeque::new()],
        next_id: 0,
    };
}

static SCHEDULER: Mutex<Scheduler> = Mutex::new(Scheduler::EMPTY);

pub fn spawn(name: &'static str, priority: Priority, entry: fn()) -> u64 {
    without_interrupts(|| {
        let mut stack = alloc::vec![0u8; STACK_SIZE];
        let frame = synth_frame(&mut stack);
        let mut scheduler = SCHEDULER.lock();
        scheduler.next_id += 1;
        let id = scheduler.next_id;
        scheduler.ready[priority as usize].push_back(Task {
            id,
            name,
            priority,
            state: State::Ready,
            frame,
            entry,
            stack,
            slice_used: 0,
            used_ticks: 0,
        });
        id
    })
}

fn synth_frame(stack: &mut [u8]) -> usize {
    let base = stack.as_ptr() as usize;
    let top = (base + stack.len()) & !0xf;
    let frame = top - FRAME_SIZE;
    let offset = frame - base;
    let mut words = [0u64; FRAME_QWORDS];
    words[16] = task_entry as *const () as usize as u64;
    words[17] = u64::from(gdt::kernel_code());
    words[18] = INITIAL_RFLAGS;
    words[19] = frame as u64;
    words[20] = u64::from(gdt::kernel_data());
    for (index, word) in words.iter().enumerate() {
        let slot = offset + index * 8;
        stack[slot..slot + 8].copy_from_slice(&word.to_ne_bytes());
    }
    frame
}

extern "C" fn task_entry() {
    let entry = without_interrupts(|| SCHEDULER.lock().current.as_ref().map(|task| task.entry));
    if let Some(entry) = entry {
        entry();
    }
    without_interrupts(|| {
        if let Some(task) = SCHEDULER.lock().current.as_mut() {
            task.state = State::Finished;
        }
    });
    yield_now();
    crate::arch::cpu::halt();
}

pub fn start() -> ! {
    let frame = without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        let mut picked = None;
        for queue in scheduler.ready.iter_mut() {
            if let Some(mut task) = queue.pop_front() {
                task.state = State::Running;
                picked = Some(task);
                break;
            }
        }
        let task = picked.expect("no task to start");
        let frame = task.frame;
        scheduler.current = Some(task);
        frame
    });
    println!("[sched] first task in");
    trap::enter(frame)
}

pub fn tick(frame: usize) -> usize {
    crate::arch::pit::advance();
    let expired = without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        match scheduler.current.as_mut() {
            Some(task) => {
                task.used_ticks += 1;
                task.slice_used += 1;
                let expired = task.slice_used >= SLICE_TICKS;
                if expired {
                    task.slice_used = 0;
                }
                expired
            }
            None => false,
        }
    });
    if expired { switch(frame) } else { frame }
}

pub fn switch(frame: usize) -> usize {
    let mut scheduler = SCHEDULER.lock();
    let Some(current) = scheduler.current.as_mut() else {
        return frame;
    };
    current.frame = frame;
    let mut picked = None;
    for queue in scheduler.ready.iter_mut() {
        if let Some(mut task) = queue.pop_front() {
            task.state = State::Running;
            task.slice_used = 0;
            picked = Some(task);
            break;
        }
    }
    let Some(next) = picked else {
        return frame;
    };
    let next_frame = next.frame;
    let previous = scheduler
        .current
        .replace(next)
        .expect("current task missing");
    if previous.state == State::Finished {
        drop(previous);
    } else {
        let mut previous = previous;
        previous.state = State::Ready;
        scheduler.ready[previous.priority as usize].push_back(previous);
    }
    next_frame
}

pub fn yield_now() {
    unsafe {
        asm!("int 0x81");
    }
}

pub fn snapshot() -> Vec<TaskInfo> {
    without_interrupts(|| {
        let scheduler = SCHEDULER.lock();
        let mut tasks = Vec::new();
        if let Some(task) = &scheduler.current {
            tasks.push(TaskInfo {
                id: task.id,
                name: task.name,
                priority: task.priority,
                state: State::Running,
                cpu_ms: task.used_ticks * 10,
            });
        }
        for queue in &scheduler.ready {
            for task in queue {
                tasks.push(TaskInfo {
                    id: task.id,
                    name: task.name,
                    priority: task.priority,
                    state: task.state,
                    cpu_ms: task.used_ticks * 10,
                });
            }
        }
        tasks
    })
}
