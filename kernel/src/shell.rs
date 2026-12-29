use crate::print;
use crate::println;
use crate::task::ipc;

const PROMPT: &str = "mitis> ";
const HELP: &str = "commands: help, info, nfetch, tasks, clear, uptime, yield, halt";

pub fn run() {
    println!();
    println!("{}", HELP);
    print!("{}", PROMPT);
    let mut line: heapless_line::Line = heapless_line::Line::new();
    loop {
        let Ok(message) = ipc::recv(0) else {
            return;
        };
        match message[0] as u8 {
            b'\n' => {
                println!();
                exec(line.text());
                line.clear();
                print!("{}", PROMPT);
            }
            0x08 => {
                if line.pop() {
                    print!("\x08");
                }
            }
            byte if byte.is_ascii_graphic() => {
                if line.push(byte) {
                    print!("{}", byte as char);
                }
            }
            _ => {}
        }
    }
}

fn exec(command: &str) {
    match command.trim() {
        "" => {}
        "help" => println!("{}", HELP),
        "info" => {
            println!("mitis 0.1.0, x86_64 microkernel in rust");
            println!("uptime {} ms", crate::arch::pit::uptime_ms());
        }
        "nfetch" => crate::nfetch::run(),
        "clear" => crate::console::clear(),
        "uptime" => println!("uptime {} ms", crate::arch::pit::uptime_ms()),
        "tasks" => {
            let tasks = crate::task::snapshot();
            println!("[tasks] {} alive", tasks.len());
            for info in tasks {
                println!(
                    "id {} {} {} {} {} {} ms",
                    info.id,
                    info.name,
                    crate::task::Domain::name(info.domain),
                    crate::task::Priority::name(info.priority),
                    crate::task::State::name(info.state),
                    info.cpu_ms
                );
            }
        }
        "yield" => {
            println!("[shell] yielding");
            crate::task::yield_now();
        }
        "halt" => {
            println!("halting");
            crate::arch::cpu::halt();
        }
        other => println!("unknown command \"{}\", try help", other),
    }
}

mod heapless_line {
    const CAPACITY: usize = 128;

    pub struct Line {
        bytes: [u8; CAPACITY],
        length: usize,
    }

    impl Line {
        pub const fn new() -> Line {
            Line {
                bytes: [0; CAPACITY],
                length: 0,
            }
        }

        pub fn push(&mut self, byte: u8) -> bool {
            if self.length == CAPACITY {
                return false;
            }
            self.bytes[self.length] = byte;
            self.length += 1;
            true
        }

        pub fn pop(&mut self) -> bool {
            if self.length == 0 {
                return false;
            }
            self.length -= 1;
            true
        }

        pub fn clear(&mut self) {
            self.length = 0;
        }

        pub fn text(&self) -> &str {
            core::str::from_utf8(&self.bytes[..self.length]).unwrap_or("")
        }
    }
}
