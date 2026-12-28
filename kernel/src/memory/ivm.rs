use crate::memory::frame::{alloc_frame, free_frame};
use crate::memory::paging;
use crate::println;
use crate::task;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use x86_64::PhysAddr;
use x86_64::structures::paging::PageTableFlags;

pub const PAGE: u64 = 4096;
pub const VM_BASE: u64 = 0x0100_0000;
pub const VM_LIMIT: u64 = 0x0400_0000;
pub const SHARED_END: u64 = 0x0180_0000;
pub const ARENA_COUNT: usize = 8;
pub const ARENA_SPAN: u64 = (VM_LIMIT - SHARED_END) / ARENA_COUNT as u64;
pub const BALL_BASE: u64 = VM_BASE;
pub const BALL_PAGES: u64 = 64;
pub const MAX_OP_PAGES: u64 = 1024;

const LEVELS: usize = 4;
const PTR_MASK: u64 = !0b111;
const FLAG_LOCKED: u64 = 1;
const FLAG_INVALIDATED: u64 = 2;
const FLAG_DELETED: u64 = 4;
const SPIN_ROUNDS: u32 = 256;
const SCAN_ATTEMPTS: u32 = 4;
const SKIP_RETRIES: u32 = 8;
const LOCK_ATTEMPT_CAP: u32 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Head,
    Separator,
    Ball,
    Anon,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IvError {
    Range,
    TooBig,
    NoSpace,
    NoFrame,
}

struct Node {
    start: u64,
    end: u64,
    kind: Kind,
    height: u32,
    next: AtomicU64,
    skips: [AtomicU64; LEVELS - 1],
}

const fn zero_skips() -> [AtomicU64; LEVELS - 1] {
    [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]
}

static HEAD_NODE: Node = Node {
    start: 0,
    end: VM_BASE,
    kind: Kind::Head,
    height: LEVELS as u32,
    next: AtomicU64::new(0),
    skips: zero_skips(),
};

static RNG: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
static MAP_OPS: AtomicU64 = AtomicU64::new(0);
static UNMAP_OPS: AtomicU64 = AtomicU64::new(0);
static ALLOC_OPS: AtomicU64 = AtomicU64::new(0);
static QUERY_OPS: AtomicU64 = AtomicU64::new(0);
static LOCK_WAITS: AtomicU64 = AtomicU64::new(0);
static LOCK_RESTARTS: AtomicU64 = AtomicU64::new(0);
static CLAIM_RETRIES: AtomicU64 = AtomicU64::new(0);
static ARENA_HITS: AtomicU64 = AtomicU64::new(0);
static ARENA_MISSES: AtomicU64 = AtomicU64::new(0);
static PAGES_MAPPED: AtomicU64 = AtomicU64::new(0);
static PAGES_FREED: AtomicU64 = AtomicU64::new(0);
static STRESS_EVERY: AtomicU64 = AtomicU64::new(0);
static STRESS_LOCK: AtomicU64 = AtomicU64::new(0);
static STRESS_COMMIT: AtomicU64 = AtomicU64::new(0);
static HINTS: [AtomicU64; 8] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

#[derive(Clone, Copy)]
pub struct Stats {
    pub map_ops: u64,
    pub unmap_ops: u64,
    pub alloc_ops: u64,
    pub query_ops: u64,
    pub lock_waits: u64,
    pub lock_restarts: u64,
    pub claim_retries: u64,
    pub arena_hits: u64,
    pub arena_misses: u64,
    pub pages_mapped: u64,
    pub pages_freed: u64,
}

pub struct Report {
    pub nodes: usize,
    pub anon: usize,
    pub ball_pages: u64,
}

fn head() -> &'static Node {
    &HEAD_NODE
}

fn node_of(ptr: u64) -> &'static Node {
    unsafe { &*((ptr as usize) as *const Node) }
}

fn addr_of(node: &Node) -> u64 {
    (node as *const Node) as usize as u64
}

fn leak_node(start: u64, end: u64, kind: Kind, height: u32) -> &'static Node {
    Box::leak(Box::new(Node {
        start,
        end,
        kind,
        height,
        next: AtomicU64::new(0),
        skips: zero_skips(),
    }))
}

fn rng_next() -> u64 {
    let mut value = RNG.load(Ordering::Relaxed);
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    RNG.store(value, Ordering::Relaxed);
    value
}

fn fresh_height() -> u32 {
    let bits = rng_next();
    let mut height = 1u32;
    while height < LEVELS as u32 && (bits >> (height - 1)) & 1 == 0 {
        height += 1;
    }
    height
}

fn arena_base(index: usize) -> u64 {
    SHARED_END + index as u64 * ARENA_SPAN
}

pub fn arena_usable(index: usize) -> (u64, u64) {
    (arena_base(index) + PAGE, arena_base(index) + ARENA_SPAN)
}

fn arena_index(addr: u64) -> Option<usize> {
    if !(SHARED_END..VM_LIMIT).contains(&addr) {
        return None;
    }
    Some(((addr - SHARED_END) / ARENA_SPAN) as usize)
}

fn user_flags() -> PageTableFlags {
    PageTableFlags::PRESENT
        | PageTableFlags::WRITABLE
        | PageTableFlags::USER_ACCESSIBLE
        | PageTableFlags::NO_EXECUTE
}

fn spin_wait() {
    for _ in 0..SPIN_ROUNDS {
        core::hint::spin_loop();
    }
}

pub fn set_stress(every: u64) {
    STRESS_EVERY.store(every, Ordering::Relaxed);
}

fn stress_point(counter: &AtomicU64) {
    let every = STRESS_EVERY.load(Ordering::Relaxed);
    if every == 0 {
        return;
    }
    let count = counter.fetch_add(1, Ordering::Relaxed) + 1;
    if count.is_multiple_of(every) {
        task::yield_now();
    }
}

fn walk_pred(key: u64) -> &'static Node {
    let mut cursor = head();
    loop {
        let value = cursor.next.load(Ordering::Acquire);
        let ptr = value & PTR_MASK;
        if ptr == 0 {
            return cursor;
        }
        let node = node_of(ptr);
        if value & FLAG_INVALIDATED != 0 || node.end <= key {
            cursor = node;
        } else {
            return cursor;
        }
    }
}

fn walk_level(level: usize, key: u64) -> &'static Node {
    let mut cursor = head();
    loop {
        let value = cursor.skips[level - 1].load(Ordering::Acquire);
        let ptr = value & PTR_MASK;
        if value & FLAG_DELETED != 0 || ptr == 0 {
            return cursor;
        }
        let node = node_of(ptr);
        if node.end <= key {
            cursor = node;
        } else {
            return cursor;
        }
    }
}

enum LockTry {
    Locked,
    Wait,
    Restart,
}

fn try_lock(node: &'static Node) -> LockTry {
    let value = node.next.load(Ordering::Acquire);
    if value & FLAG_INVALIDATED != 0 {
        return LockTry::Restart;
    }
    if value & FLAG_LOCKED != 0 {
        return LockTry::Wait;
    }
    if node
        .next
        .compare_exchange(
            value,
            value | FLAG_LOCKED,
            Ordering::Acquire,
            Ordering::Relaxed,
        )
        .is_ok()
    {
        LockTry::Locked
    } else {
        LockTry::Wait
    }
}

fn unlock_all(held: &[&'static Node]) {
    for node in held {
        loop {
            let value = node.next.load(Ordering::Acquire);
            if node
                .next
                .compare_exchange(
                    value,
                    value & !FLAG_LOCKED,
                    Ordering::Release,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                break;
            }
        }
    }
}

fn lock_interval(start: u64, end: u64) -> Vec<&'static Node> {
    let mut held: Vec<&'static Node> = Vec::new();
    let mut attempts: u32 = 0;
    'restart: loop {
        held.clear();
        attempts += 1;
        if attempts > LOCK_ATTEMPT_CAP {
            panic!("ivm: interval lock livelock");
        }
        let pred = walk_pred(start);
        match try_lock(pred) {
            LockTry::Locked => {}
            LockTry::Wait => {
                LOCK_WAITS.fetch_add(1, Ordering::Relaxed);
                spin_wait();
                continue 'restart;
            }
            LockTry::Restart => {
                LOCK_RESTARTS.fetch_add(1, Ordering::Relaxed);
                continue 'restart;
            }
        }
        held.push(pred);
        let mut cursor = pred.next.load(Ordering::Acquire) & PTR_MASK;
        while cursor != 0 {
            let node = node_of(cursor);
            if node.start >= end {
                break;
            }
            match try_lock(node) {
                LockTry::Locked => {}
                LockTry::Wait => {
                    unlock_all(&held);
                    LOCK_WAITS.fetch_add(1, Ordering::Relaxed);
                    spin_wait();
                    continue 'restart;
                }
                LockTry::Restart => {
                    unlock_all(&held);
                    LOCK_RESTARTS.fetch_add(1, Ordering::Relaxed);
                    continue 'restart;
                }
            }
            held.push(node);
            cursor = node.next.load(Ordering::Acquire) & PTR_MASK;
        }
        return held;
    }
}

fn mark_skip(node: &'static Node, level: usize) {
    loop {
        let value = node.skips[level - 1].load(Ordering::Acquire);
        if value & FLAG_DELETED != 0 {
            return;
        }
        if node.skips[level - 1]
            .compare_exchange(
                value,
                value | FLAG_DELETED,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            return;
        }
    }
}

fn unlink_skip(node: &'static Node, level: usize) {
    for _ in 0..SKIP_RETRIES {
        let pred_level = walk_level(level, node.start);
        let value = pred_level.skips[level - 1].load(Ordering::Acquire);
        if value & PTR_MASK != addr_of(node) {
            return;
        }
        let target = node.skips[level - 1].load(Ordering::Acquire) & PTR_MASK;
        if pred_level.skips[level - 1]
            .compare_exchange(value, target, Ordering::Release, Ordering::Relaxed)
            .is_ok()
        {
            return;
        }
    }
}

fn skip_target(level: usize, key: u64) -> u64 {
    let pred_level = walk_level(level, key);
    pred_level.skips[level - 1].load(Ordering::Acquire) & PTR_MASK
}

fn publish_skips(chain: &[&'static Node]) {
    let mut top = 1usize;
    for node in chain {
        top = top.max(node.height as usize);
    }
    for (index, node) in chain.iter().enumerate() {
        for level in 1..node.height as usize {
            let target = match chain[index + 1..]
                .iter()
                .find(|next| next.height as usize > level)
            {
                Some(next) => addr_of(next),
                None => skip_target(level, node.end),
            };
            node.skips[level - 1].store(target, Ordering::Relaxed);
        }
    }
    for level in 1..top {
        let Some(first) = chain.iter().find(|node| node.height as usize > level) else {
            continue;
        };
        for _ in 0..SKIP_RETRIES {
            let pred_level = walk_level(level, first.start);
            let value = pred_level.skips[level - 1].load(Ordering::Acquire);
            if pred_level.skips[level - 1]
                .compare_exchange(value, addr_of(first), Ordering::Release, Ordering::Relaxed)
                .is_ok()
            {
                break;
            }
        }
    }
}

fn unmap_pages(start: u64, pages: u64) {
    for index in 0..pages {
        if let Some(frame) = paging::unmap_page(start + index * PAGE) {
            free_frame(frame);
            PAGES_FREED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn commit_swap(
    start: u64,
    end: u64,
    value: Option<Kind>,
    held: &[&'static Node],
    fresh: &[PhysAddr],
) {
    let pred = held[0];
    let olds = &held[1..];
    let mut chain: Vec<&'static Node> = Vec::new();
    if let Some(first) = olds.first()
        && first.start < start
    {
        chain.push(leak_node(first.start, start, first.kind, fresh_height()));
    }
    if let Some(kind) = value {
        chain.push(leak_node(start, end, kind, fresh_height()));
    }
    if let Some(last) = olds.last()
        && last.end > end
    {
        chain.push(leak_node(end, last.end, last.kind, fresh_height()));
    }
    let succ = match olds.last() {
        Some(last) => last.next.load(Ordering::Acquire) & PTR_MASK,
        None => pred.next.load(Ordering::Acquire) & PTR_MASK,
    };
    for index in 0..chain.len() {
        let target = if index + 1 < chain.len() {
            addr_of(chain[index + 1])
        } else {
            succ
        };
        chain[index].next.store(target, Ordering::Relaxed);
    }
    for node in olds {
        for level in (1..node.height as usize).rev() {
            mark_skip(node, level);
        }
    }
    for node in olds {
        for level in (1..node.height as usize).rev() {
            unlink_skip(node, level);
        }
    }
    for node in olds {
        let lo = node.start.max(start);
        let hi = node.end.min(end);
        if hi > lo {
            unmap_pages(lo, (hi - lo) / PAGE);
        }
    }
    if value.is_some() {
        for (index, frame) in fresh.iter().enumerate() {
            paging::map_user_page(start + index as u64 * PAGE, *frame, user_flags());
            PAGES_MAPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
    let old_value = pred.next.load(Ordering::Acquire);
    if old_value & FLAG_LOCKED == 0 {
        panic!("ivm: predecessor lock missing at commit");
    }
    let new_first = chain.first().map(|node| addr_of(node)).unwrap_or(succ);
    if pred
        .next
        .compare_exchange(old_value, new_first, Ordering::Release, Ordering::Relaxed)
        .is_err()
    {
        panic!("ivm: predecessor changed under the lock");
    }
    for node in olds {
        let value = node.next.load(Ordering::Acquire);
        node.next
            .store((value & PTR_MASK) | FLAG_INVALIDATED, Ordering::Release);
    }
    publish_skips(&chain);
}

fn region_bounds(arena: Option<usize>, fallback: bool) -> (u64, u64) {
    match arena.filter(|_| !fallback) {
        Some(index) => arena_usable(index),
        None => (VM_BASE, SHARED_END),
    }
}

fn hint_of(arena: Option<usize>, fallback: bool, lo: u64, hi: u64) -> u64 {
    match arena {
        Some(index) if !fallback => HINTS[index].load(Ordering::Relaxed).clamp(lo, hi - PAGE),
        _ => lo,
    }
}

pub fn alloc_in(arena: Option<usize>, pages: u64) -> Result<u64, IvError> {
    if pages == 0 || pages > MAX_OP_PAGES {
        return Err(IvError::TooBig);
    }
    let len = pages * PAGE;
    let mut fresh: Vec<PhysAddr> = Vec::new();
    for _ in 0..pages {
        match alloc_frame() {
            Some(frame) => {
                paging::zero_frame(frame);
                fresh.push(frame);
            }
            None => {
                for frame in &fresh {
                    free_frame(*frame);
                }
                return Err(IvError::NoFrame);
            }
        }
    }
    let mut fallback = false;
    for _ in 0..SCAN_ATTEMPTS {
        let (lo, hi) = region_bounds(arena, fallback);
        let mut cursor = walk_pred(hint_of(arena, fallback, lo, hi));
        let mut claimed = None;
        while claimed.is_none() {
            let value = cursor.next.load(Ordering::Acquire);
            if value & FLAG_INVALIDATED != 0 {
                cursor = node_of(value & PTR_MASK);
                continue;
            }
            let ptr = value & PTR_MASK;
            let gap_lo = cursor.end.max(lo).min(hi);
            let gap_hi = if ptr == 0 {
                hi
            } else {
                node_of(ptr).start.min(hi)
            };
            if gap_hi >= gap_lo && gap_hi - gap_lo >= len {
                let node = leak_node(gap_lo, gap_lo + len, Kind::Anon, fresh_height());
                node.next.store(value & PTR_MASK, Ordering::Relaxed);
                match cursor.next.compare_exchange(
                    value,
                    addr_of(node),
                    Ordering::Release,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        if let Some(index) = arena.filter(|_| !fallback) {
                            ARENA_HITS.fetch_add(1, Ordering::Relaxed);
                            HINTS[index].store(gap_lo, Ordering::Relaxed);
                        }
                        for (index, frame) in fresh.iter().enumerate() {
                            paging::map_user_page(
                                gap_lo + index as u64 * PAGE,
                                *frame,
                                user_flags(),
                            );
                            PAGES_MAPPED.fetch_add(1, Ordering::Relaxed);
                        }
                        ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
                        claimed = Some(gap_lo);
                    }
                    Err(_) => {
                        let again = cursor.next.load(Ordering::Acquire);
                        if again & FLAG_LOCKED != 0 {
                            LOCK_WAITS.fetch_add(1, Ordering::Relaxed);
                            spin_wait();
                        } else {
                            CLAIM_RETRIES.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                continue;
            }
            if ptr == 0 {
                break;
            }
            cursor = node_of(ptr);
        }
        if let Some(gap) = claimed {
            return Ok(gap);
        }
        if arena.is_some() && !fallback {
            ARENA_MISSES.fetch_add(1, Ordering::Relaxed);
            fallback = true;
            continue;
        }
        for frame in &fresh {
            free_frame(*frame);
        }
        return Err(IvError::NoSpace);
    }
    for frame in &fresh {
        free_frame(*frame);
    }
    Err(IvError::NoSpace)
}

pub fn map_at(start: u64, pages: u64, kind: Kind) -> Result<(), IvError> {
    if start < VM_BASE || !start.is_multiple_of(PAGE) || pages == 0 || pages > MAX_OP_PAGES {
        return Err(IvError::Range);
    }
    let end = start + pages * PAGE;
    if end > VM_LIMIT {
        return Err(IvError::Range);
    }
    let mut fresh: Vec<PhysAddr> = Vec::new();
    for _ in 0..pages {
        match alloc_frame() {
            Some(frame) => {
                paging::zero_frame(frame);
                fresh.push(frame);
            }
            None => {
                for frame in &fresh {
                    free_frame(*frame);
                }
                return Err(IvError::NoFrame);
            }
        }
    }
    let held = lock_interval(start, end);
    stress_point(&STRESS_LOCK);
    commit_swap(start, end, Some(kind), &held, &fresh);
    stress_point(&STRESS_COMMIT);
    MAP_OPS.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

pub fn unmap(start: u64, pages: u64) -> Result<(), IvError> {
    if start < VM_BASE || !start.is_multiple_of(PAGE) || pages == 0 || pages > MAX_OP_PAGES {
        return Err(IvError::Range);
    }
    let end = start + pages * PAGE;
    if end > VM_LIMIT {
        return Err(IvError::Range);
    }
    let held = lock_interval(start, end);
    stress_point(&STRESS_LOCK);
    commit_swap(start, end, None, &held, &[]);
    stress_point(&STRESS_COMMIT);
    UNMAP_OPS.fetch_add(1, Ordering::Relaxed);
    if let Some(index) = arena_index(start) {
        HINTS[index].fetch_min(start, Ordering::Relaxed);
    }
    Ok(())
}

pub fn query(addr: u64) -> Option<(u64, u64, Kind)> {
    QUERY_OPS.fetch_add(1, Ordering::Relaxed);
    if !(VM_BASE..VM_LIMIT).contains(&addr) {
        return None;
    }
    let mut node = head();
    let mut level = LEVELS - 1;
    while level >= 1 {
        let value = node.skips[level - 1].load(Ordering::Acquire);
        let ptr = value & PTR_MASK;
        if value & FLAG_DELETED == 0 && ptr != 0 {
            let next = node_of(ptr);
            if next.start <= addr {
                node = next;
                continue;
            }
        }
        level -= 1;
    }
    if (node.start..node.end).contains(&addr) {
        return Some((node.start, node.end, node.kind));
    }
    loop {
        let value = node.next.load(Ordering::Acquire);
        let ptr = value & PTR_MASK;
        if ptr == 0 {
            return None;
        }
        let next = node_of(ptr);
        if value & FLAG_INVALIDATED != 0 {
            node = next;
            continue;
        }
        if next.end <= addr {
            node = next;
            continue;
        }
        if next.start <= addr {
            return Some((next.start, next.end, next.kind));
        }
        return None;
    }
}

pub fn validate() -> Result<Report, &'static str> {
    let mut report = Report {
        nodes: 0,
        anon: 0,
        ball_pages: 0,
    };
    let mut seen: Vec<u64> = Vec::new();
    let mut cursor = head();
    let mut prev_end = 0u64;
    let ball_end = BALL_BASE + BALL_PAGES * PAGE;
    loop {
        let value = cursor.next.load(Ordering::Acquire);
        if value & (FLAG_LOCKED | FLAG_INVALIDATED) != 0 {
            return Err("flagged node in a quiescent walk");
        }
        let ptr = value & PTR_MASK;
        if ptr == 0 {
            break;
        }
        if seen.contains(&ptr) {
            return Err("cycle in the base list");
        }
        seen.push(ptr);
        let node = node_of(ptr);
        if node.start < prev_end {
            return Err("disorder in the base list");
        }
        if node.start >= node.end
            || !node.start.is_multiple_of(PAGE)
            || !node.end.is_multiple_of(PAGE)
        {
            return Err("bad interval");
        }
        if node.end > VM_LIMIT || node.start < VM_BASE {
            return Err("interval outside the region");
        }
        if node.kind == Kind::Anon {
            report.anon += 1;
        }
        if node.end > BALL_BASE && node.start < ball_end {
            if !matches!(node.kind, Kind::Ball | Kind::Anon) {
                return Err("foreign kind inside the ball");
            }
            let lo = node.start.max(BALL_BASE);
            let hi = node.end.min(ball_end);
            report.ball_pages += (hi - lo) / PAGE;
        }
        report.nodes += 1;
        prev_end = node.end;
        cursor = node;
    }
    if report.ball_pages != BALL_PAGES {
        return Err("ball coverage broken");
    }
    for index in 0..ARENA_COUNT {
        let base = arena_base(index);
        let found = seen
            .iter()
            .any(|ptr| node_of(*ptr).start == base && node_of(*ptr).kind == Kind::Separator);
        if !found {
            return Err("separator missing");
        }
    }
    for level in 1..LEVELS {
        let mut node = head();
        let mut level_end = 0u64;
        loop {
            let value = node.skips[level - 1].load(Ordering::Acquire);
            let ptr = value & PTR_MASK;
            if ptr == 0 {
                break;
            }
            let next = node_of(ptr);
            if next.start < level_end {
                return Err("disorder in a skip list");
            }
            if !seen.contains(&ptr) {
                let detail = alloc::format!(
                    "skip {} node {:#x}-{:#x} flagged {:#x} outside the base list",
                    level,
                    next.start,
                    next.end,
                    value & !PTR_MASK
                );
                println!("[ivm] {}", detail);
                return Err("skip node outside the base list");
            }
            level_end = next.end;
            node = next;
        }
    }
    Ok(report)
}

pub fn init() {
    for index in 0..BALL_PAGES {
        let Some(frame) = alloc_frame() else {
            panic!("no frame for the ball");
        };
        paging::zero_frame(frame);
        paging::map_user_page(BALL_BASE + index * PAGE, frame, user_flags());
    }
    PAGES_MAPPED.fetch_add(BALL_PAGES, Ordering::Relaxed);
    let ball = leak_node(BALL_BASE, BALL_BASE + BALL_PAGES * PAGE, Kind::Ball, 2);
    let mut separators: Vec<&'static Node> = Vec::new();
    for index in 0..ARENA_COUNT {
        let base = arena_base(index);
        separators.push(leak_node(base, base + PAGE, Kind::Separator, LEVELS as u32));
    }
    head().next.store(addr_of(ball), Ordering::Relaxed);
    ball.next.store(addr_of(separators[0]), Ordering::Relaxed);
    for index in 0..separators.len() {
        let target = if index + 1 < separators.len() {
            addr_of(separators[index + 1])
        } else {
            0
        };
        separators[index].next.store(target, Ordering::Relaxed);
    }
    head().skips[0].store(addr_of(ball), Ordering::Relaxed);
    head().skips[1].store(addr_of(separators[0]), Ordering::Relaxed);
    head().skips[2].store(addr_of(separators[0]), Ordering::Relaxed);
    ball.skips[0].store(addr_of(separators[0]), Ordering::Relaxed);
    for (index, separator) in separators.iter().enumerate() {
        for level in 1..LEVELS {
            let target = if index + 1 < separators.len() {
                addr_of(separators[index + 1])
            } else {
                0
            };
            separator.skips[level - 1].store(target, Ordering::Relaxed);
        }
    }
    println!(
        "[ivm] region {:#x}-{:#x} arenas {} ball {} pages",
        VM_BASE, VM_LIMIT, ARENA_COUNT, BALL_PAGES
    );
}

fn expect(condition: bool, what: &'static str) {
    if !condition {
        panic!("ivm self-test: {}", what);
    }
}

pub fn self_test() {
    let (alo, _ahi) = arena_usable(0);
    map_at(alo, 4, Kind::Anon).expect("self-test map");
    expect(
        query(alo) == Some((alo, alo + 4 * PAGE, Kind::Anon)),
        "query head",
    );
    expect(
        query(alo + 3 * PAGE + 128) == Some((alo, alo + 4 * PAGE, Kind::Anon)),
        "query inside",
    );
    expect(query(alo + 4 * PAGE).is_none(), "query past the end");
    unmap(alo, 4).expect("self-test unmap");
    expect(query(alo).is_none(), "query after unmap");
    validate().expect("self-test validate");

    let first = alloc_in(Some(0), 4).expect("self-test alloc first");
    let second = alloc_in(Some(0), 4).expect("self-test alloc second");
    expect(second == first + 4 * PAGE, "hint moves forward");
    unmap(first, 4).expect("self-test unmap first");
    let third = alloc_in(Some(0), 4).expect("self-test alloc third");
    expect(third == first, "hint moves back to freed space");
    unmap(second, 4).expect("self-test unmap second");
    unmap(third, 4).expect("self-test unmap third");
    validate().expect("self-test validate");

    let wide = alloc_in(Some(0), 8).expect("self-test alloc wide");
    unmap(wide + 2 * PAGE, 4).expect("self-test split");
    validate().expect("self-test validate after split");
    expect(query(wide + 4 * PAGE).is_none(), "query the split hole");
    expect(query(wide).is_some(), "query the left remain");
    map_at(wide + 2 * PAGE, 4, Kind::Anon).expect("self-test merge");
    expect(query(wide + 4 * PAGE).is_some(), "query after merge");
    map_at(wide + 3 * PAGE, 2, Kind::Anon).expect("self-test overwrite");
    validate().expect("self-test validate after overwrite");
    unmap(wide, 8).expect("self-test unmap wide");
    expect(query(wide).is_none(), "query after wide unmap");
    validate().expect("self-test validate");

    let left = alloc_in(Some(0), 300).expect("self-test arena fill left");
    let right = alloc_in(Some(0), 300).expect("self-test arena fill right");
    let big = alloc_in(Some(0), 1024).expect("self-test shared fallback");
    expect(
        (VM_BASE..SHARED_END).contains(&big),
        "fallback lands in the shared region",
    );
    unmap(left, 300).expect("self-test unmap left");
    unmap(right, 300).expect("self-test unmap right");
    unmap(big, 1024).expect("self-test unmap big");

    expect(
        unmap(VM_BASE - PAGE, 1).is_err(),
        "unmap below the region rejected",
    );
    expect(
        unmap(BALL_BASE + 128, 1).is_err(),
        "unaligned unmap rejected",
    );
    expect(alloc_in(Some(0), 0).is_err(), "zero page alloc rejected");
    expect(
        alloc_in(Some(0), MAX_OP_PAGES + 1).is_err(),
        "oversized alloc rejected",
    );
    expect(
        map_at(VM_LIMIT - PAGE, 2, Kind::Anon).is_err(),
        "map beyond the limit rejected",
    );

    let report = validate().expect("self-test final validate");
    println!("[ivm] self-test ok nodes {}", report.nodes);
}

pub fn stats() -> Stats {
    Stats {
        map_ops: MAP_OPS.load(Ordering::Relaxed),
        unmap_ops: UNMAP_OPS.load(Ordering::Relaxed),
        alloc_ops: ALLOC_OPS.load(Ordering::Relaxed),
        query_ops: QUERY_OPS.load(Ordering::Relaxed),
        lock_waits: LOCK_WAITS.load(Ordering::Relaxed),
        lock_restarts: LOCK_RESTARTS.load(Ordering::Relaxed),
        claim_retries: CLAIM_RETRIES.load(Ordering::Relaxed),
        arena_hits: ARENA_HITS.load(Ordering::Relaxed),
        arena_misses: ARENA_MISSES.load(Ordering::Relaxed),
        pages_mapped: PAGES_MAPPED.load(Ordering::Relaxed),
        pages_freed: PAGES_FREED.load(Ordering::Relaxed),
    }
}
