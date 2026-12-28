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
const NO_BUDGET: u64 = u64::MAX;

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
    Throttled,
    Finished,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Running => "running",
            State::Blocked => "blocked",
            State::Throttled => "throttled",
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
    xref: Option<u64>,
    sc: SchedulingContext,
}

#[derive(Clone, Copy)]
pub struct SchedulingContext {
    pub budget: u64,
    pub remaining: u64,
    pub period_ticks: u64,
    pub refill_at_ms: u64,
    pub passive: bool,
    pub donor: Option<u64>,
    pub throttles: u64,
    pub refills: u64,
}

impl SchedulingContext {
    pub const fn none() -> SchedulingContext {
        SchedulingContext {
            budget: NO_BUDGET,
            remaining: NO_BUDGET,
            period_ticks: 0,
            refill_at_ms: 0,
            passive: false,
            donor: None,
            throttles: 0,
            refills: 0,
        }
    }

    pub const fn budget(budget: u64, period_ticks: u64) -> SchedulingContext {
        SchedulingContext {
            budget,
            remaining: budget,
            period_ticks,
            refill_at_ms: 0,
            passive: false,
            donor: None,
            throttles: 0,
            refills: 0,
        }
    }

    pub const fn passive() -> SchedulingContext {
        SchedulingContext {
            budget: 0,
            remaining: 0,
            period_ticks: 0,
            refill_at_ms: 0,
            passive: true,
            donor: None,
            throttles: 0,
            refills: 0,
        }
    }
}

pub struct TaskInfo {
    pub id: u64,
    pub name: &'static str,
    pub priority: Priority,
    pub state: State,
    pub domain: Domain,
    pub cpu_ms: u64,
    pub sc_budget: u64,
    pub sc_left: u64,
    pub passive: bool,
    pub throttles: u64,
    pub refills: u64,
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
    expired: VecDeque<Task>,
    donated_ticks: u64,
    next_id: u64,
}

impl Scheduler {
    const EMPTY: Scheduler = Scheduler {
        current: None,
        ready: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
        endpoints: Vec::new(),
        expired: VecDeque::new(),
        donated_ticks: 0,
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
            xref: None,
            sc: SchedulingContext::none(),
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
            xref: None,
            sc: SchedulingContext::none(),
        });
        id
    })
}

pub fn spawn_with_sc(
    name: &'static str,
    priority: Priority,
    sc: SchedulingContext,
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
            xref: None,
            sc,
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

pub fn current_id() -> Option<u64> {
    without_interrupts(|| SCHEDULER.lock().current.as_ref().map(|task| task.id))
}

pub fn ticks_of(id: u64) -> u64 {
    without_interrupts(|| {
        let scheduler = SCHEDULER.lock();
        if let Some(task) = scheduler.current.as_ref().filter(|task| task.id == id) {
            return task.used_ticks;
        }
        for queue in &scheduler.ready {
            if let Some(task) = queue.iter().find(|task| task.id == id) {
                return task.used_ticks;
            }
        }
        for endpoint in scheduler.endpoints.iter().flatten() {
            if let Some(task) = endpoint.senders.iter().find(|task| task.id == id) {
                return task.used_ticks;
            }
            if let Some(task) = endpoint.receivers.iter().find(|task| task.id == id) {
                return task.used_ticks;
            }
        }
        if let Some(task) = scheduler.expired.iter().find(|task| task.id == id) {
            return task.used_ticks;
        }
        0
    })
}

pub fn donated_ticks() -> u64 {
    without_interrupts(|| SCHEDULER.lock().donated_ticks)
}

fn refill(scheduler: &mut Scheduler, now: u64) {
    let mut index = 0;
    while index < scheduler.expired.len() {
        let due = {
            let task = &scheduler.expired[index];
            task.sc.refill_at_ms <= now && !task.sc.passive
        };
        if due {
            let Some(mut task) = scheduler.expired.remove(index) else {
                index += 1;
                continue;
            };
            task.sc.remaining = task.sc.budget;
            task.state = State::Ready;
            task.sc.refills += 1;
            let priority = task.priority as usize;
            scheduler.ready[priority].push_back(task);
        } else {
            index += 1;
        }
    }
}

enum DonorCharge {
    Charged(bool),
    Missing,
}

fn charge_donor(scheduler: &mut Scheduler, donor_id: u64, now: u64) -> DonorCharge {
    for queue in scheduler.ready.iter_mut() {
        for index in 0..queue.len() {
            if queue[index].id != donor_id {
                continue;
            }
            let task = &mut queue[index];
            if task.sc.remaining > 0 {
                task.sc.remaining -= 1;
            }
            let exhausted = task.sc.remaining == 0 && task.sc.budget != NO_BUDGET;
            if exhausted && let Some(mut donor) = queue.remove(index) {
                donor.state = State::Throttled;
                donor.sc.refill_at_ms = now + donor.sc.period_ticks * crate::arch::pit::TICK_MS;
                donor.sc.throttles += 1;
                donor.sc.donor = None;
                scheduler.expired.push_back(donor);
            }
            return DonorCharge::Charged(exhausted);
        }
    }
    for endpoint in scheduler.endpoints.iter_mut().flatten() {
        for task in endpoint
            .senders
            .iter_mut()
            .chain(endpoint.receivers.iter_mut())
        {
            if task.id != donor_id {
                continue;
            }
            if task.sc.remaining > 0 {
                task.sc.remaining -= 1;
            }
            let exhausted = task.sc.remaining == 0 && task.sc.budget != NO_BUDGET;
            return DonorCharge::Charged(exhausted);
        }
    }
    for task in scheduler.expired.iter_mut() {
        if task.id == donor_id {
            if task.sc.remaining > 0 {
                task.sc.remaining -= 1;
            }
            let exhausted = task.sc.remaining == 0 && task.sc.budget != NO_BUDGET;
            return DonorCharge::Charged(exhausted);
        }
    }
    DonorCharge::Missing
}

fn charge_own(sc: &mut SchedulingContext) -> bool {
    if sc.budget == NO_BUDGET {
        return false;
    }
    if sc.remaining > 0 {
        sc.remaining -= 1;
    }
    sc.remaining == 0
}

pub fn tick(frame: usize) -> usize {
    crate::arch::pit::advance();
    let expired = without_interrupts(|| {
        let scheduler = &mut *SCHEDULER.lock();
        let now = crate::arch::pit::uptime_ms();
        refill(scheduler, now);
        let (donor_id, slice_expired) = match scheduler.current.as_mut() {
            Some(task) => {
                task.used_ticks += 1;
                task.slice_used += 1;
                let slice_expired = task.slice_used >= SLICE_TICKS;
                if slice_expired {
                    task.slice_used = 0;
                }
                (task.sc.donor, slice_expired)
            }
            None => (None, false),
        };
        let mut out_of_budget = false;
        match donor_id {
            Some(donor_id) => match charge_donor(scheduler, donor_id, now) {
                DonorCharge::Charged(donor_out) => {
                    scheduler.donated_ticks += 1;
                    if donor_out {
                        if let Some(task) = scheduler.current.as_mut() {
                            task.sc.donor = None;
                        }
                        out_of_budget = true;
                    }
                }
                DonorCharge::Missing => {
                    if let Some(task) = scheduler.current.as_mut() {
                        task.sc.donor = None;
                        out_of_budget = charge_own(&mut task.sc);
                    }
                }
            },
            None => {
                if let Some(task) = scheduler.current.as_mut() {
                    out_of_budget = charge_own(&mut task.sc);
                }
            }
        }
        slice_expired || out_of_budget
    });
    if expired { switch(frame) } else { frame }
}

pub fn switch(frame: usize) -> usize {
    let scheduler = &mut *SCHEDULER.lock();
    if let Some(mut current) = scheduler.current.take() {
        current.frame = frame;
        match current.ipc_wait.take() {
            Some((index, ParkKind::Sender)) => {
                let slot = scheduler.endpoints[index]
                    .as_mut()
                    .expect("missing endpoint");
                if let Some(mut receiver) = slot.receivers.pop_front() {
                    receiver.ipc_message = current.ipc_message;
                    if let Some(handle) = current.xref.take() {
                        let _ = crate::xheap::deliver(handle, receiver.id);
                    }
                    if receiver.sc.passive {
                        receiver.sc.donor = Some(current.id);
                    }
                    receiver.slice_used = 0;
                    deliver_ipc_frame(&receiver);
                    place(receiver, scheduler);
                    place(current, scheduler);
                } else {
                    current.state = State::Blocked;
                    slot.senders.push_back(current);
                }
            }
            Some((index, ParkKind::Receiver)) => {
                current.sc.donor = None;
                let slot = scheduler.endpoints[index]
                    .as_mut()
                    .expect("missing endpoint");
                if let Some(mut sender) = slot.senders.pop_front() {
                    current.ipc_message = sender.ipc_message;
                    if let Some(handle) = sender.xref.take() {
                        let _ = crate::xheap::deliver(handle, current.id);
                    }
                    deliver_ipc_frame(&current);
                    if current.sc.passive {
                        current.sc.donor = Some(sender.id);
                    }
                    place(sender, scheduler);
                    place(current, scheduler);
                } else {
                    current.state = State::Blocked;
                    slot.receivers.push_back(current);
                }
            }
            None => {
                if current.state == State::Finished {
                    drop(current);
                } else {
                    place(current, scheduler);
                }
            }
        }
    }
    pick_next(scheduler)
}

fn place(mut task: Task, scheduler: &mut Scheduler) {
    let borrowed = task.sc.passive && task.sc.donor.is_some();
    if !borrowed && task.sc.budget != NO_BUDGET && task.sc.remaining == 0 {
        task.state = State::Throttled;
        task.sc.refill_at_ms =
            crate::arch::pit::uptime_ms() + task.sc.period_ticks * crate::arch::pit::TICK_MS;
        task.sc.throttles += 1;
        task.sc.donor = None;
        scheduler.expired.push_back(task);
        return;
    }
    task.state = State::Ready;
    let priority = task.priority;
    scheduler.ready[priority as usize].push_back(task);
}

fn deliver_ipc_frame(task: &Task) {
    if task.domain != Domain::User {
        return;
    }
    for (slot, index) in trap::FRAME_MESSAGE.iter().enumerate() {
        write_frame_word(task.frame, *index, task.ipc_message[slot]);
    }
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
pub const SYS_PORT_IN: u64 = 3;
pub const SYS_PORT_OUT: u64 = 4;
pub const SYS_IRQ_BIND: u64 = 5;
pub const SYS_DEV_MAP: u64 = 6;
pub const SYS_DMA_ALLOC: u64 = 7;
pub const SYS_XNEW: u64 = 8;
pub const SYS_XWRITE: u64 = 9;
pub const SYS_XREAD: u64 = 10;
pub const SYS_XFREE: u64 = 11;
pub const SYS_XSEND: u64 = 12;
pub const SYS_VM_MAP: u64 = 13;
pub const SYS_VM_UNMAP: u64 = 14;
pub const SYS_VM_QUERY: u64 = 15;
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

pub fn wake_irq_receiver(endpoint: usize, message: Message) -> bool {
    without_interrupts(|| {
        let scheduler = &mut *SCHEDULER.lock();
        let Some(slot) = scheduler
            .endpoints
            .get_mut(endpoint)
            .and_then(|entry| entry.as_mut())
        else {
            return false;
        };
        let position = slot.receivers.iter().position(
            |task| matches!(task.ipc_wait, Some((index, ParkKind::Receiver)) if index == endpoint),
        );
        let Some(position) = position else {
            return false;
        };
        let Some(mut receiver) = slot.receivers.remove(position) else {
            return false;
        };
        receiver.ipc_message = message;
        deliver_ipc_frame(&receiver);
        receiver.slice_used = 0;
        place(receiver, scheduler);
        true
    })
}

pub fn syscall(frame: usize) -> usize {
    let op = frame_word(frame, trap::FRAME_RAX);
    let a0 = frame_word(frame, trap::FRAME_RDI);
    let a1 = frame_word(frame, trap::FRAME_RSI);
    let a2 = frame_word(frame, trap::FRAME_RDX);
    let a3 = frame_word(frame, trap::FRAME_RCX);
    match op {
        SYS_EXIT => {
            without_interrupts(|| {
                if let Some(task) = SCHEDULER.lock().current.as_mut() {
                    task.state = State::Finished;
                }
            });
            switch(frame)
        }
        SYS_SEND => resolve(frame, ipc::arm_send(a0 as usize, message_from_frame(frame))),
        SYS_RECV => recv_dispatch(frame, a0 as usize),
        SYS_PORT_IN => ret1(frame, crate::dev::port_in(a0 as usize, a1 as u16, a2)),
        SYS_PORT_OUT => ret0(frame, crate::dev::port_out(a0 as usize, a1 as u16, a2, a3)),
        SYS_IRQ_BIND => ret0(frame, crate::dev::bind_irq(a0 as usize, a1 as usize)),
        SYS_DEV_MAP => ret2(frame, crate::dev::map_bar(a0 as usize, a1)),
        SYS_DMA_ALLOC => ret2(frame, crate::dev::dma_alloc(a0 as usize, a1)),
        SYS_XNEW => match current_id() {
            Some(owner) => ret1(frame, crate::xheap::alloc(owner)),
            None => ret0(frame, Err(ipc::error_code(ipc::IpcError::NotATask))),
        },
        SYS_XWRITE => match current_id() {
            Some(owner) => ret0(frame, crate::xheap::write_user(a0, owner, a1, a2)),
            None => ret0(frame, Err(ipc::error_code(ipc::IpcError::NotATask))),
        },
        SYS_XREAD => match current_id() {
            Some(owner) => ret0(frame, crate::xheap::read_user(a0, owner, a1, a2)),
            None => ret0(frame, Err(ipc::error_code(ipc::IpcError::NotATask))),
        },
        SYS_XFREE => match current_id() {
            Some(owner) => ret0(frame, crate::xheap::release(a0, owner)),
            None => ret0(frame, Err(ipc::error_code(ipc::IpcError::NotATask))),
        },
        SYS_XSEND => xsend(frame, a0 as usize, a1, a2, a3),
        SYS_VM_MAP => ret1(frame, crate::memory::space::sys_map(a0)),
        SYS_VM_UNMAP => ret0(frame, crate::memory::space::sys_unmap(a0, a1)),
        SYS_VM_QUERY => ret1(frame, crate::memory::space::sys_query(a0)),
        _ => {
            write_frame_word(frame, trap::FRAME_RAX, ERR_BAD_OP);
            frame
        }
    }
}

fn recv_dispatch(frame: usize, slot: usize) -> usize {
    match ipc::arm_recv(slot) {
        Ok(ipc::Armed::Deliver(message)) => {
            write_frame_word(frame, trap::FRAME_RAX, 0);
            for (position, index) in trap::FRAME_MESSAGE.iter().enumerate() {
                write_frame_word(frame, *index, message[position]);
            }
            frame
        }
        Ok(ipc::Armed::Wait) => {
            write_frame_word(frame, trap::FRAME_RAX, 0);
            switch(frame)
        }
        Err(error) => {
            write_frame_word(frame, trap::FRAME_RAX, ipc::error_code(error));
            frame
        }
    }
}

fn xsend(frame: usize, slot: usize, handle: u64, w0: u64, w2: u64) -> usize {
    let Some(owner) = current_id() else {
        return ret0(frame, Err(ipc::error_code(ipc::IpcError::NotATask)));
    };
    if crate::xheap::take(handle, owner).is_err() {
        return ret0(frame, Err(crate::xheap::ERR_XHEAP));
    }
    let message = [w0, handle, w2, frame_word(frame, trap::FRAME_R8)];
    match ipc::arm_send_with_xref(slot, message, Some(handle)) {
        Ok(()) => resolve(frame, Ok(())),
        Err(error) => {
            let _ = crate::xheap::rollback(handle, owner);
            ret0(frame, Err(ipc::error_code(error)))
        }
    }
}

fn ret0(frame: usize, result: Result<(), u64>) -> usize {
    let code = match result {
        Ok(()) => 0,
        Err(code) => code,
    };
    write_frame_word(frame, trap::FRAME_RAX, code);
    frame
}

fn ret1(frame: usize, result: Result<u64, u64>) -> usize {
    match result {
        Ok(value) => {
            write_frame_word(frame, trap::FRAME_RAX, 0);
            write_frame_word(frame, trap::FRAME_RSI, value);
        }
        Err(code) => write_frame_word(frame, trap::FRAME_RAX, code),
    }
    frame
}

fn ret2(frame: usize, result: Result<(u64, u64), u64>) -> usize {
    match result {
        Ok((first, second)) => {
            write_frame_word(frame, trap::FRAME_RAX, 0);
            write_frame_word(frame, trap::FRAME_RSI, first);
            write_frame_word(frame, trap::FRAME_RDX, second);
        }
        Err(code) => write_frame_word(frame, trap::FRAME_RAX, code),
    }
    frame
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
        for task in &scheduler.expired {
            tasks.push(info_of(task));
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
        sc_budget: task.sc.budget,
        sc_left: task.sc.remaining,
        passive: task.sc.passive,
        throttles: task.sc.throttles,
        refills: task.sc.refills,
    }
}
