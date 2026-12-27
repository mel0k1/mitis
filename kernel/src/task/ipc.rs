use super::ParkKind;
use super::SCHEDULER;
use super::yield_now;
use alloc::vec::Vec;
use x86_64::instructions::interrupts::without_interrupts;

pub type Message = [u64; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcError {
    BadSlot,
    NoRights,
    NotATask,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Rights(u8);

impl Rights {
    pub const SEND: Rights = Rights(1);
    pub const RECV: Rights = Rights(2);

    pub const fn union(self, other: Rights) -> Rights {
        Rights(self.0 | other.0)
    }

    pub const fn contains(self, other: Rights) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn within(self, other: Rights) -> bool {
        self.0 & !other.0 == 0
    }

    pub fn describe(self) -> &'static str {
        match self.0 {
            1 => "send",
            2 => "recv",
            3 => "send|recv",
            _ => "none",
        }
    }
}

#[derive(Clone, Copy)]
pub enum CapObject {
    Endpoint(usize),
}

#[derive(Clone, Copy)]
pub struct Capability {
    pub object: CapObject,
    pub rights: Rights,
}

pub fn create_endpoint() -> Result<usize, IpcError> {
    without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        let index = match scheduler.endpoints.iter().position(Option::is_none) {
            Some(index) => index,
            None => {
                scheduler.endpoints.push(None);
                scheduler.endpoints.len() - 1
            }
        };
        scheduler.endpoints[index] = Some(super::Endpoint::EMPTY);
        let current = scheduler.current.as_mut().ok_or(IpcError::NotATask)?;
        let slot = current
            .caps
            .iter()
            .position(Option::is_none)
            .unwrap_or(current.caps.len());
        if slot == current.caps.len() {
            current.caps.push(None);
        }
        current.caps[slot] = Some(Capability {
            object: CapObject::Endpoint(index),
            rights: Rights::SEND.union(Rights::RECV),
        });
        Ok(slot)
    })
}

pub fn mint(dst: usize, src: usize, rights: Rights) -> Result<(), IpcError> {
    without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        let current = scheduler.current.as_mut().ok_or(IpcError::NotATask)?;
        let source = current
            .caps
            .get(src)
            .copied()
            .flatten()
            .ok_or(IpcError::BadSlot)?;
        if !rights.within(source.rights) {
            return Err(IpcError::NoRights);
        }
        if current.caps.len() <= dst {
            current.caps.resize(dst + 1, None);
        }
        if current.caps[dst].is_some() {
            return Err(IpcError::BadSlot);
        }
        current.caps[dst] = Some(Capability {
            object: source.object,
            rights,
        });
        Ok(())
    })
}

pub fn delete(slot: usize) -> Result<(), IpcError> {
    without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        let current = scheduler.current.as_mut().ok_or(IpcError::NotATask)?;
        match current.caps.get_mut(slot) {
            Some(Some(_)) => {
                current.caps[slot] = None;
                Ok(())
            }
            _ => Err(IpcError::BadSlot),
        }
    })
}

pub fn read_cap(slot: usize) -> Result<Capability, IpcError> {
    without_interrupts(|| {
        let scheduler = SCHEDULER.lock();
        let current = scheduler.current.as_ref().ok_or(IpcError::NotATask)?;
        current
            .caps
            .get(slot)
            .copied()
            .flatten()
            .ok_or(IpcError::BadSlot)
    })
}

pub fn error_code(error: IpcError) -> u64 {
    match error {
        IpcError::BadSlot => 1,
        IpcError::NoRights => 2,
        IpcError::NotATask => 3,
    }
}

pub(super) fn arm_send(slot: usize, message: Message) -> Result<(), IpcError> {
    without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        let current = scheduler.current.as_mut().ok_or(IpcError::NotATask)?;
        let cap = current
            .caps
            .get(slot)
            .copied()
            .flatten()
            .ok_or(IpcError::BadSlot)?;
        let CapObject::Endpoint(index) = cap.object;
        if !cap.rights.contains(Rights::SEND) {
            return Err(IpcError::NoRights);
        }
        current.ipc_message = message;
        current.ipc_wait = Some((index, ParkKind::Sender));
        Ok(())
    })
}

pub(super) fn arm_recv(slot: usize) -> Result<(), IpcError> {
    without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        let current = scheduler.current.as_mut().ok_or(IpcError::NotATask)?;
        let cap = current
            .caps
            .get(slot)
            .copied()
            .flatten()
            .ok_or(IpcError::BadSlot)?;
        let CapObject::Endpoint(index) = cap.object;
        if !cap.rights.contains(Rights::RECV) {
            return Err(IpcError::NoRights);
        }
        current.ipc_wait = Some((index, ParkKind::Receiver));
        Ok(())
    })
}

pub fn send(slot: usize, message: Message) -> Result<(), IpcError> {
    let armed = arm_send(slot, message);
    if armed.is_ok() {
        yield_now();
    }
    armed
}

pub fn recv(slot: usize) -> Result<Message, IpcError> {
    let armed = arm_recv(slot);
    if armed.is_ok() {
        yield_now();
    }
    armed?;
    let message = without_interrupts(|| {
        let scheduler = SCHEDULER.lock();
        scheduler.current.as_ref().map(|task| task.ipc_message)
    });
    Ok(message.unwrap_or_default())
}

pub fn slots() -> Vec<(usize, &'static str)> {
    without_interrupts(|| {
        let scheduler = SCHEDULER.lock();
        let current = scheduler.current.as_ref();
        match current {
            Some(task) => task
                .caps
                .iter()
                .enumerate()
                .filter_map(|(slot, cap)| cap.map(|cap| (slot, cap.rights.describe())))
                .collect(),
            None => Vec::new(),
        }
    })
}
