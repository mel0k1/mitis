use crate::arch::pit;
use crate::println;
use crate::task;

const ROUNDS: u64 = 3;
const PULSE_STEP_MS: u64 = 150;
const TICKER_STEP_MS: u64 = 400;
const MONITOR_AT_MS: u64 = 4500;

pub fn pulse() {
    run("pulse", PULSE_STEP_MS);
}

pub fn ticker_a() {
    run("t1", TICKER_STEP_MS);
}

pub fn ticker_b() {
    run("t2", TICKER_STEP_MS);
}

pub fn monitor() {
    while pit::uptime_ms() < MONITOR_AT_MS {
        task::yield_now();
    }
    let tasks = task::snapshot();
    println!("[tasks] {} alive", tasks.len());
    for info in tasks {
        println!(
            "id {} {} {} {} {} ms",
            info.id,
            info.name,
            task::Priority::name(info.priority),
            task::State::name(info.state),
            info.cpu_ms
        );
    }
}

fn run(name: &'static str, step_ms: u64) {
    for round in 1..=ROUNDS {
        let start = pit::uptime_ms();
        while pit::uptime_ms().saturating_sub(start) < step_ms {
            core::hint::spin_loop();
        }
        println!("[{name}] {round}");
    }
    println!("[{name}] done");
}
