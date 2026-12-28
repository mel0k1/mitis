use crate::arch::gdt;
use crate::arch::trap;
use crate::println;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::arch::asm;
use spin::Mutex;
use x86_64::instructions::interrupts::without_interrupts;

pub mod ipc;

use ipc::Capability;
use ipc::Message;

const PRIORITY_LEVELS: usize = 3;
const SLICE_TICKS: u64 = 5;
const STACK_SIZE: usize = 64 * 1024;
const FRAME_QWORDS: usize = 22;
const FRAME_SIZE: usize = FRAME_QWORDS * 8;
const INITIAL_RFLAGS: u64 = 0x202;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    High = 0,
    Normal = 1,
    Idle = 2,
}

impl Priority {
    pub fn name(self) -> &'static str {
        match self {
            Priority::High => "high",
            Priority::Normal => "normal",
            Priority::Idle => "idle",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    Running,
    Blocked,
    Finished,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Running => "running",
            State::Blocked => "blocked",
            State::Finished => "finished",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Domain {
    Kernel,
    User,
}

impl Domain {
    pub fn name(self) -> &'static str {
        match self {
            Domain::Kernel => "kernel",
            Domain::User => "user",
        }
    }
}

pub struct Task {
    pub id: u64,
    pub name: &'static str,
    pub priority: Priority,
    pub state: State,
    pub domain: Domain,
    frame: usize,
    entry: fn(),
    kstack_top: usize,
    #[allow(dead_code)]
    stack: Vec<u8>,
    slice_used: u64,
    used_ticks: u64,
    caps: Vec<Option<Capability>>,
    ipc_message: Message,
    ipc_wait: Option<(usize, ParkKind)>,
}

pub struct TaskInfo {
    pub id: u64,
    pub name: &'static str,
    pub priority: Priority,
    pub state: State,
    pub domain: Domain,
    pub cpu_ms: u64,
}

enum ParkKind {
    Sender,
    Receiver,
}

struct Endpoint {
    senders: VecDeque<Task>,
    receivers: VecDeque<Task>,
}

impl Endpoint {
    const EMPTY: Endpoint = Endpoint {
        senders: VecDeque::new(),
        receivers: VecDeque::new(),
    };
}

struct Scheduler {
    current: Option<Task>,
    ready: [VecDeque<Task>; PRIORITY_LEVELS],
    endpoints: Vec<Option<Endpoint>>,
    next_id: u64,
}

impl Scheduler {
    const EMPTY: Scheduler = Scheduler {
        current: None,
        ready: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
        endpoints: Vec::new(),
        next_id: 0,
    };
}

static SCHEDULER: Mutex<Scheduler> = Mutex::new(Scheduler::EMPTY);

pub fn spawn(name: &'static str, priority: Priority, entry: fn()) -> u64 {
    spawn_with_caps(name, priority, entry, Vec::new())
}

pub fn spawn_with_caps(
    name: &'static str,
    priority: Priority,
    entry: fn(),
    caps: Vec<(usize, Capability)>,
) -> u64 {
    without_interrupts(|| {
        let mut stack = alloc::vec![0u8; STACK_SIZE];
        let frame = synth_frame(&mut stack);
        let kstack_top = stack.as_ptr() as usize + STACK_SIZE;
        let mut scheduler = SCHEDULER.lock();
        scheduler.next_id += 1;
        let id = scheduler.next_id;
        scheduler.ready[priority as usize].push_back(Task {
            id,
            name,
            priority,
            state: State::Ready,
            domain: Domain::Kernel,
            frame,
            entry,
            kstack_top,
            stack,
            slice_used: 0,
            used_ticks: 0,
            caps: cspace(&caps),
            ipc_message: [0; 4],
            ipc_wait: None,
        });
        id
    })
}

pub fn spawn_user(
    name: &'static str,
    entry: usize,
    stack_top: usize,
    caps: Vec<(usize, Capability)>,
) -> u64 {
    without_interrupts(|| {
        let mut stack = alloc::vec![0u8; STACK_SIZE];
        let frame = synth_user_frame(&mut stack, entry, stack_top);
        let kstack_top = stack.as_ptr() as usize + STACK_SIZE;
        let mut scheduler = SCHEDULER.lock();
        scheduler.next_id += 1;
        let id = scheduler.next_id;
        scheduler.ready[Priority::Normal as usize].push_back(Task {
            id,
            name,
            priority: Priority::Normal,
            state: State::Ready,
            domain: Domain::User,
            frame,
            entry: dead_entry,
            kstack_top,
            stack,
            slice_used: 0,
            used_ticks: 0,
            caps: cspace(&caps),
            ipc_message: [0; 4],
            ipc_wait: None,
        });
        id
    })
}

fn cspace(caps: &[(usize, Capability)]) -> Vec<Option<Capability>> {
    let mut space: Vec<Option<Capability>> = Vec::new();
    for (slot, capability) in caps {
        if space.len() <= *slot {
            space.resize(*slot + 1, None);
        }
        space[*slot] = Some(*capability);
    }
    space
}

fn dead_entry() {
    crate::arch::cpu::halt();
}

fn synth_frame(stack: &mut [u8]) -> usize {
    let base = stack.as_ptr() as usize;
    let top = (base + stack.len()) & !0xf;
    let frame = top - FRAME_SIZE;
    let offset = frame - base;
    let mut words = [0u64; FRAME_QWORDS];
    words[17] = task_entry as *const () as usize as u64;
    words[18] = u64::from(gdt::kernel_code());
    words[19] = INITIAL_RFLAGS;
    words[20] = frame as u64;
    words[21] = u64::from(gdt::kernel_data());
    for (index, word) in words.iter().enumerate() {
        let slot = offset + index * 8;
        stack[slot..slot + 8].copy_from_slice(&word.to_ne_bytes());
    }
    frame
}

fn synth_user_frame(stack: &mut [u8], entry: usize, stack_top: usize) -> usize {
    let base = stack.as_ptr() as usize;
    let top = (base + stack.len()) & !0xf;
    let frame = top - FRAME_SIZE;
    let offset = frame - base;
    let mut words = [0u64; FRAME_QWORDS];
    words[17] = entry as u64;
    words[18] = u64::from(gdt::user_code());
    words[19] = INITIAL_RFLAGS;
    words[20] = stack_top as u64;
    words[21] = u64::from(gdt::user_data());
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
    if let Some(mut current) = scheduler.current.take() {
        current.frame = frame;
        match current.ipc_wait.take() {
            Some((index, ParkKind::Sender)) => {
                let slot = scheduler.endpoints[index]
                    .as_mut()
                    .expect("missing endpoint");
                if let Some(mut receiver) = slot.receivers.pop_front() {
                    receiver.ipc_message = current.ipc_message;
                    wake(receiver, &mut scheduler.ready);
                    requeue(current, &mut scheduler.ready);
                } else {
                    current.state = State::Blocked;
                    slot.senders.push_back(current);
                }
            }
            Some((index, ParkKind::Receiver)) => {
                let slot = scheduler.endpoints[index]
                    .as_mut()
                    .expect("missing endpoint");
                if let Some(sender) = slot.senders.pop_front() {
                    current.ipc_message = sender.ipc_message;
                    wake(sender, &mut scheduler.ready);
                    requeue(current, &mut scheduler.ready);
                } else {
                    current.state = State::Blocked;
                    slot.receivers.push_back(current);
                }
            }
            None => {
                if current.state == State::Finished {
                    drop(current);
                } else {
                    requeue(current, &mut scheduler.ready);
                }
            }
        }
    }
    pick_next(&mut scheduler)
}

fn requeue(mut task: Task, ready: &mut [VecDeque<Task>; PRIORITY_LEVELS]) {
    task.state = State::Ready;
    let priority = task.priority;
    ready[priority as usize].push_back(task);
}

fn wake(mut task: Task, ready: &mut [VecDeque<Task>; PRIORITY_LEVELS]) {
    if task.domain == Domain::User {
        for (slot, index) in trap::FRAME_MESSAGE.iter().enumerate() {
            write_frame_word(task.frame, *index, task.ipc_message[slot]);
        }
    }
    task.state = State::Ready;
    task.slice_used = 0;
    let priority = task.priority;
    ready[priority as usize].push_back(task);
}

fn write_frame_word(frame: usize, index: usize, word: u64) {
    unsafe {
        ((frame + index * 8) as *mut u64).write_volatile(word);
    }
}

fn frame_word(frame: usize, index: usize) -> u64 {
    unsafe { ((frame + index * 8) as *const u64).read() }
}

fn pick_next(scheduler: &mut Scheduler) -> usize {
    for queue in scheduler.ready.iter_mut() {
        if let Some(mut task) = queue.pop_front() {
            task.state = State::Running;
            task.slice_used = 0;
            if task.domain == Domain::User {
                gdt::set_privilege_stack(task.kstack_top as u64);
            }
            let frame = task.frame;
            scheduler.current = Some(task);
            return frame;
        }
    }
    panic!("no runnable task");
}

pub const SYS_EXIT: u64 = 0;
pub const SYS_SEND: u64 = 1;
pub const SYS_RECV: u64 = 2;
const ERR_BAD_OP: u64 = 4;

pub fn kill_current(frame: usize) -> usize {
    let name = without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        match scheduler.current.as_mut() {
            Some(task) => {
                task.state = State::Finished;
                Some(task.name)
            }
            None => None,
        }
    });
    if let Some(name) = name {
        println!("[fault] {} killed", name);
    }
    switch(frame)
}

pub fn syscall(frame: usize) -> usize {
    let op = frame_word(frame, trap::FRAME_RAX);
    let slot = frame_word(frame, trap::FRAME_RDI) as usize;
    match op {
        SYS_EXIT => {
            without_interrupts(|| {
                if let Some(task) = SCHEDULER.lock().current.as_mut() {
                    task.state = State::Finished;
                }
            });
            switch(frame)
        }
        SYS_SEND => resolve(frame, ipc::arm_send(slot, message_from_frame(frame))),
        SYS_RECV => resolve(frame, ipc::arm_recv(slot)),
        _ => {
            write_frame_word(frame, trap::FRAME_RAX, ERR_BAD_OP);
            frame
        }
    }
}

fn resolve(frame: usize, armed: Result<(), ipc::IpcError>) -> usize {
    match armed {
        Ok(()) => {
            write_frame_word(frame, trap::FRAME_RAX, 0);
            switch(frame)
        }
        Err(error) => {
            write_frame_word(frame, trap::FRAME_RAX, ipc::error_code(error));
            frame
        }
    }
}

fn message_from_frame(frame: usize) -> Message {
    let mut message = [0u64; 4];
    for (slot, index) in trap::FRAME_MESSAGE.iter().enumerate() {
        message[slot] = frame_word(frame, *index);
    }
    message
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
            tasks.push(info_of(task));
        }
        for queue in &scheduler.ready {
            for task in queue {
                tasks.push(info_of(task));
            }
        }
        for endpoint in scheduler.endpoints.iter().flatten() {
            for task in &endpoint.senders {
                tasks.push(info_of(task));
            }
            for task in &endpoint.receivers {
                tasks.push(info_of(task));
            }
        }
        tasks
    })
}

fn info_of(task: &Task) -> TaskInfo {
    TaskInfo {
        id: task.id,
        name: task.name,
        priority: task.priority,
        state: task.state,
        domain: task.domain,
        cpu_ms: task.used_ticks * 10,
    }
}
