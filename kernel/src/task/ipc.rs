use super::ParkKind;
use super::SCHEDULER;
use super::yield_now;
use alloc::vec::Vec;
use x86_64::instructions::interrupts::without_interrupts;

use crate::xheap;

pub type Message = [u64; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcError {
    BadSlot,
    NoRights,
    NotATask,
    NoHandle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Rights(u8);

impl Rights {
    pub const SEND: Rights = Rights(1);
    pub const RECV: Rights = Rights(2);
    pub const USE: Rights = Rights(4);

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
            4 => "use",
            5 => "send|use",
            6 => "recv|use",
            7 => "send|recv|use",
            _ => "none",
        }
    }
}

#[derive(Clone, Copy)]
pub enum CapObject {
    Endpoint(usize),
    IOPort(u16, u16),
    Irq(u8),
    Device(usize),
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

fn grant(object: CapObject) -> Result<usize, IpcError> {
    without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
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
            object,
            rights: Rights::USE,
        });
        Ok(slot)
    })
}

pub fn grant_ioport(base: u16, len: u16) -> Result<usize, IpcError> {
    grant(CapObject::IOPort(base, len))
}

pub fn grant_irq(irq: u8) -> Result<usize, IpcError> {
    grant(CapObject::Irq(irq))
}

pub fn grant_device(index: usize) -> Result<usize, IpcError> {
    let slot = grant(CapObject::Device(index))?;
    crate::arch::pci::enable(index);
    Ok(slot)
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
        IpcError::NoHandle => 6,
    }
}

pub(super) enum Armed {
    Deliver(Message),
    Wait,
}

pub(super) fn arm_send(slot: usize, message: Message) -> Result<(), IpcError> {
    arm_send_with_xref(slot, message, None)
}

pub(super) fn arm_send_with_xref(
    slot: usize,
    message: Message,
    xref: Option<u64>,
) -> Result<(), IpcError> {
    without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        let current = scheduler.current.as_mut().ok_or(IpcError::NotATask)?;
        let cap = current
            .caps
            .get(slot)
            .copied()
            .flatten()
            .ok_or(IpcError::BadSlot)?;
        let CapObject::Endpoint(index) = cap.object else {
            return Err(IpcError::NoRights);
        };
        if !cap.rights.contains(Rights::SEND) {
            return Err(IpcError::NoRights);
        }
        current.ipc_message = message;
        current.xref = xref;
        current.ipc_wait = Some((index, ParkKind::Sender));
        Ok(())
    })
}

pub(super) fn arm_recv(slot: usize) -> Result<Armed, IpcError> {
    without_interrupts(|| {
        let mut scheduler = SCHEDULER.lock();
        let current = scheduler.current.as_mut().ok_or(IpcError::NotATask)?;
        let cap = current
            .caps
            .get(slot)
            .copied()
            .flatten()
            .ok_or(IpcError::BadSlot)?;
        let CapObject::Endpoint(index) = cap.object else {
            return Err(IpcError::NoRights);
        };
        if !cap.rights.contains(Rights::RECV) {
            return Err(IpcError::NoRights);
        }
        if let Some(message) = crate::dev::take_irq(index) {
            current.ipc_message = message;
            return Ok(Armed::Deliver(message));
        }
        current.ipc_wait = Some((index, ParkKind::Receiver));
        Ok(Armed::Wait)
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
    match arm_recv(slot)? {
        Armed::Deliver(message) => Ok(message),
        Armed::Wait => {
            yield_now();
            let message = without_interrupts(|| {
                let scheduler = SCHEDULER.lock();
                scheduler.current.as_ref().map(|task| task.ipc_message)
            });
            Ok(message.unwrap_or_default())
        }
    }
}

pub fn send_rref(slot: usize, rref: xheap::RRef, tag: u64) -> Result<(), IpcError> {
    let handle = rref.handle();
    let owner = super::current_id().ok_or(IpcError::NotATask)?;
    xheap::take(handle, owner).map_err(|_| IpcError::NoHandle)?;
    match arm_send_with_xref(slot, [tag, handle, 0, 0], Some(handle)) {
        Ok(()) => {
            core::mem::forget(rref);
            yield_now();
            Ok(())
        }
        Err(error) => {
            let _ = xheap::abandon(handle);
            core::mem::forget(rref);
            Err(error)
        }
    }
}

pub fn recv_rref(slot: usize) -> Result<(Message, xheap::RRef), IpcError> {
    let message = recv(slot)?;
    match xheap::RRef::from_delivered(message[1]) {
        Some(rref) => Ok((message, rref)),
        None => Err(IpcError::NoHandle),
    }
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
