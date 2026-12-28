#![no_std]
#![no_main]

use core::panic::PanicInfo;
use userspace::{
    console_line, dma_read_u64, dma_write_u64, mmio_read32, mmio_read64, mmio_write32,
    mmio_write64, sys_dev_map, sys_dma_alloc, sys_exit, sys_recv, sys_send,
};

const DEV: u64 = 0;
const SVC: u64 = 1;
const CONSOLE: u64 = 2;

const CAP: u64 = 0x0;
const CC: u64 = 0x14;
const CSTS: u64 = 0x1c;
const AQA: u64 = 0x24;
const ASQ: u64 = 0x28;
const ACQ: u64 = 0x30;
const DOORBELLS: u64 = 0x1000;

const CREATE_IO_SQ: u32 = 0x01;
const CREATE_IO_CQ: u32 = 0x05;
const IO_READ: u32 = 0x02;
const NVM_CSS: u64 = 1;

const QUEUE_ENTRIES: u64 = 8;
const ENTRY_QWORDS: usize = 8;
const CQE_QWORDS: usize = 2;
const READY_SPINS: u64 = 20_000_000;
const COMPLETION_SPINS: u64 = 20_000_000;

const ERR_TIMEOUT: u64 = 1;
const ERR_OP: u64 = 3;

struct Mmio {
    base: u64,
    dstrd: u64,
}

impl Mmio {
    fn read32(&self, offset: u64) -> u32 {
        mmio_read32(self.base + offset)
    }

    fn write32(&self, offset: u64, value: u32) {
        mmio_write32(self.base + offset, value);
    }

    fn write64(&self, offset: u64, value: u64) {
        mmio_write64(self.base + offset, value);
    }

    fn sq_bell(&self, qid: u64) -> u64 {
        DOORBELLS + ((2 * qid) << (self.dstrd + 2))
    }

    fn cq_bell(&self, qid: u64) -> u64 {
        DOORBELLS + (((2 * qid) + 1) << (self.dstrd + 2))
    }

    fn ready(&self) -> bool {
        self.read32(CSTS) & 1 == 1
    }
}

struct Sq {
    va: u64,
    tail: usize,
}

struct Cq {
    va: u64,
    head: usize,
    phase: u32,
}

impl Sq {
    fn write_entry(&self, entry: &[u64; ENTRY_QWORDS]) {
        let base = self.tail * ENTRY_QWORDS;
        for (index, word) in entry.iter().enumerate() {
            dma_write_u64(self.va, base + index, *word);
        }
    }

    fn ring(&mut self, mmio: &Mmio, qid: u64) {
        self.tail = (self.tail + 1) % QUEUE_ENTRIES as usize;
        mmio.write32(mmio.sq_bell(qid), self.tail as u32);
    }
}

impl Cq {
    fn wait(&mut self, mmio: &Mmio, qid: u64) -> Result<(), (u64, u64)> {
        for _ in 0..COMPLETION_SPINS {
            let word0 = dma_read_u64(self.va, self.head * CQE_QWORDS);
            let word1 = dma_read_u64(self.va, self.head * CQE_QWORDS + 1);
            let dword3 = word1 >> 32;
            if (dword3 >> 16) & 1 == u64::from(self.phase) {
                let status = (dword3 >> 17) & 0x3ff;
                self.head = (self.head + 1) % QUEUE_ENTRIES as usize;
                if self.head == 0 {
                    self.phase ^= 1;
                }
                mmio.write32(mmio.cq_bell(qid), self.head as u32);
                if status != 0 {
                    return Err((word0, dword3));
                }
                return Ok(());
            }
        }
        Err((ERR_TIMEOUT, 0))
    }
}

fn admin_entry(cdw0: u32, cid: u16, prp1: u64, cdw10: u64, cdw11: u64) -> [u64; ENTRY_QWORDS] {
    let mut entry = [0u64; ENTRY_QWORDS];
    entry[0] = u64::from(cdw0 | (u32::from(cid) << 16));
    entry[3] = prp1;
    entry[5] = cdw10 | (cdw11 << 32);
    entry
}

fn read_entry(cid: u16, lba: u64, prp1: u64) -> [u64; ENTRY_QWORDS] {
    let mut entry = [0u64; ENTRY_QWORDS];
    entry[0] = u64::from(IO_READ | (u32::from(cid) << 16)) | (1 << 32);
    entry[3] = prp1;
    entry[5] = lba;
    entry[6] = 0;
    entry
}

fn main() {
    let (mmio_base, _size) = match sys_dev_map(DEV, 0) {
        Ok(pair) => pair,
        Err(_) => {
            console_line(CONSOLE, "[nvme] bar map denied");
            return;
        }
    };
    let cap = mmio_read64(mmio_base + CAP);
    if ((cap >> 37) & 0x7f & NVM_CSS) == 0 {
        console_line(CONSOLE, "[nvme] nvm css missing");
        return;
    }
    let mmio = Mmio {
        base: mmio_base,
        dstrd: (cap >> 32) & 0xf,
    };
    let (admin_sq_va, admin_sq_phys) = match sys_dma_alloc(DEV, 1) {
        Ok(pair) => pair,
        Err(_) => {
            console_line(CONSOLE, "[nvme] dma denied");
            return;
        }
    };
    let (admin_cq_va, admin_cq_phys) = match sys_dma_alloc(DEV, 1) {
        Ok(pair) => pair,
        Err(_) => {
            console_line(CONSOLE, "[nvme] dma denied");
            return;
        }
    };
    let (io_sq_va, io_sq_phys) = match sys_dma_alloc(DEV, 1) {
        Ok(pair) => pair,
        Err(_) => {
            console_line(CONSOLE, "[nvme] dma denied");
            return;
        }
    };
    let (io_cq_va, io_cq_phys) = match sys_dma_alloc(DEV, 1) {
        Ok(pair) => pair,
        Err(_) => {
            console_line(CONSOLE, "[nvme] dma denied");
            return;
        }
    };
    let (data_va, data_phys) = match sys_dma_alloc(DEV, 1) {
        Ok(pair) => pair,
        Err(_) => {
            console_line(CONSOLE, "[nvme] dma denied");
            return;
        }
    };
    let cc = mmio.read32(CC);
    if cc & 1 == 1 {
        mmio.write32(CC, cc & !1);
        for _ in 0..READY_SPINS {
            if mmio.read32(CSTS) & 1 == 0 {
                break;
            }
        }
        if mmio.read32(CSTS) & 1 == 1 {
            console_line(CONSOLE, "[nvme] shutdown stuck");
            return;
        }
    }
    mmio.write64(ASQ, admin_sq_phys);
    mmio.write64(ACQ, admin_cq_phys);
    mmio.write32(
        AQA,
        (QUEUE_ENTRIES - 1) as u32 | (((QUEUE_ENTRIES - 1) as u32) << 16),
    );
    mmio.write32(CC, (6 << 16) | (4 << 20) | 1);
    for _ in 0..READY_SPINS {
        if mmio.ready() {
            break;
        }
    }
    if !mmio.ready() {
        console_line(CONSOLE, "[nvme] controller stuck");
        return;
    }
    let mut admin_sq = Sq {
        va: admin_sq_va,
        tail: 0,
    };
    let mut admin_cq = Cq {
        va: admin_cq_va,
        head: 0,
        phase: 1,
    };
    let queue_dwords: u64 = QUEUE_ENTRIES - 1;
    admin_sq.write_entry(&admin_entry(
        CREATE_IO_CQ,
        1,
        io_cq_phys,
        1 | (queue_dwords << 16),
        1,
    ));
    admin_sq.ring(&mmio, 0);
    if admin_cq.wait(&mmio, 0).is_err() {
        console_line(CONSOLE, "[nvme] create cq failed");
        return;
    }
    admin_sq.write_entry(&admin_entry(
        CREATE_IO_SQ,
        2,
        io_sq_phys,
        1 | (queue_dwords << 16),
        1 | (1 << 16),
    ));
    admin_sq.ring(&mmio, 0);
    if admin_cq.wait(&mmio, 0).is_err() {
        console_line(CONSOLE, "[nvme] create sq failed");
        return;
    }
    let mut io_sq = Sq {
        va: io_sq_va,
        tail: 0,
    };
    let mut io_cq = Cq {
        va: io_cq_va,
        head: 0,
        phase: 1,
    };
    console_line(CONSOLE, "[nvme] ready");
    let mut cid: u16 = 3;
    loop {
        let Ok(message) = sys_recv(SVC) else {
            return;
        };
        if message[0] != 1 {
            let _ = sys_send(SVC, [ERR_OP, message[0], 0, 0]);
            continue;
        }
        let lba = message[1];
        io_sq.write_entry(&read_entry(cid, lba, data_phys));
        io_sq.ring(&mmio, 1);
        cid = cid.wrapping_add(1);
        match io_cq.wait(&mmio, 1) {
            Ok(()) => {
                let _ = sys_send(SVC, [0, data_va, 0, 0]);
            }
            Err((word0, dword3)) => {
                let code = if dword3 == 0 {
                    ERR_TIMEOUT
                } else {
                    (dword3 >> 17) & 0x3ff
                };
                let _ = sys_send(SVC, [code, word0, dword3, 0]);
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    main();
    sys_exit()
}

#[panic_handler]
fn on_panic(_: &PanicInfo) -> ! {
    sys_exit()
}
