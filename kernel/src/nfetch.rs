use crate::arch::pit;
use crate::boot;
use crate::memory::frame;
use crate::memory::paging;
use crate::println;
use crate::smp;
use crate::task;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const ART: &str = include_str!("../../assets/nfetch.art");
const ART_WIDTH: usize = 40;
const MIB: u64 = 1024 * 1024;

pub fn version() -> &'static str {
    "0.1.0"
}

pub fn demo() {
    while smp::aps_done() < smp::ap_count() {
        task::yield_now();
    }
    run();
}

pub fn run() {
    let art: Vec<&str> = ART.lines().collect();
    let info = info_rows();
    let rows = art.len().max(info.len());
    for index in 0..rows {
        let mut line = String::new();
        if let Some(art_line) = art.get(index) {
            line.push_str(art_line);
        }
        while line.chars().count() < ART_WIDTH {
            line.push(' ');
        }
        line.push_str("  ");
        if let Some(info_line) = info.get(index) {
            line.push_str(info_line);
        }
        println!("{}", line.trim_end());
    }
    println!(
        "[nfetch] cpus {} uptime {} s",
        smp::online_cpus(),
        pit::uptime_ms() / 1000
    );
    println!(
        "[nfetch] memory {} MiB frames {} free",
        frame::usable_mib(),
        frame::free_frames()
    );
    println!("[nfetch] summary ok");
}

fn info_rows() -> Vec<String> {
    let mut rows = Vec::new();
    rows.push(String::from("mel0k1@mitis"));
    rows.push(format!("os      mitis {} x86_64", version()));
    rows.push(String::from("kernel  microkernel in rust"));
    rows.push(format!("uptime  {} s", pit::uptime_ms() / 1000));
    rows.push(format!(
        "memory  {} MiB usable, {} MiB heap",
        frame::usable_mib(),
        paging::HEAP_SIZE / MIB
    ));
    rows.push(format!("frames  {} free", frame::free_frames()));
    rows.push(format!("cpus    {} online", smp::online_cpus()));
    rows.push(format!("tasks   {} alive", task::snapshot().len()));
    if let Some(fb) = boot::info().framebuffer.as_ref() {
        rows.push(format!("screen  {}x{}", fb.width, fb.height));
    }
    rows
}
