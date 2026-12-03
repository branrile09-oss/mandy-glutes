//! which of the title's code reads the female skeletons' breast and butt bone records, so that the place
//! each character keeps its own copy (and the code that builds it) can be found. `LEONIDA_BODY_TRACE=1`.
//!
//! Once the player is in the world, the memory pages holding those records are guarded (`PAGE_GUARD`) for a few
//! minutes. Each read or write of them raises a guard exception: the handler here notes the instruction, the
//! address and a few return addresses from the stack, steps over the instruction (trap flag) and guards the page
//! again. Nothing is changed in what the title reads or writes. At the end the guards go and a summary is logged.

use super::body_shape;
use super::log;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

const PAGE: usize = 4096;
const PAGE_GUARD: u32 = 0x100;
const GUARD_VIOLATION: u32 = 0x8000_0001;
const SINGLE_STEP: u32 = 0x8000_0004;
const TRAP_FLAG: u32 = 0x100;
const CONTINUE_EXECUTION: i32 = -1;
const CONTINUE_SEARCH: i32 = 0;
/// How long the pages stay guarded.
const WINDOW: Duration = Duration::from_secs(300);
/// Guarded pages at most.
const PAGES: usize = 64;
/// Distinct instructions noted at most.
const SLOTS: usize = 128;
const CALLERS: usize = 6;

#[repr(C)]
struct ExceptionRecord {
    code: u32,
    flags: u32,
    record: usize,
    address: usize,
    parameters: u32,
    information: [usize; 15],
}

#[repr(C)]
struct ExceptionPointers {
    record: *mut ExceptionRecord,
    context: *mut u8,
}

// x64 CONTEXT offsets.
const CTX_EFLAGS: usize = 0x44;
const CTX_RSP: usize = 0x98;
const CTX_RIP: usize = 0xF8;

#[repr(C)]
#[derive(Default)]
struct Info {
    base: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition: u16,
    size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*mut ExceptionPointers) -> i32) -> usize;
    fn VirtualProtect(address: usize, size: usize, protect: u32, old: *mut u32) -> i32;
    fn VirtualQuery(address: usize, info: *mut Info, length: usize) -> usize;
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
static PAGE_AT: [AtomicUsize; PAGES] = [const { AtomicUsize::new(0) }; PAGES];
/// Each guarded page's protection before the guard.
static PAGE_PROTECT: [AtomicU32; PAGES] = [const { AtomicU32::new(0) }; PAGES];
static RIP: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static HITS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static FIRST: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static WROTE: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
static CALLER: [[AtomicU64; CALLERS]; SLOTS] = [const { [const { AtomicU64::new(0) }; CALLERS] }; SLOTS];
static OVERFLOW: AtomicU64 = AtomicU64::new(0);
static REARMS_FAILED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The guarded page (slot + 1) this thread is stepping over, 0 for none.
    static STEPPING: Cell<usize> = const { Cell::new(0) };
}

/// The title's image, for telling its code from ours.
pub fn set_image(base: usize, size: usize) {
    IMAGE_BASE.store(base, Ordering::Relaxed);
    IMAGE_SIZE.store(size, Ordering::Relaxed);
}

fn in_image(at: usize) -> bool {
    let base = IMAGE_BASE.load(Ordering::Relaxed);
    at >= base && at < base + IMAGE_SIZE.load(Ordering::Relaxed)
}

fn slot_of(page: usize) -> Option<usize> {
    (0..PAGES).find(|&i| page != 0 && PAGE_AT[i].load(Ordering::Relaxed) == page)
}

fn guard(i: usize) -> bool {
    let page = PAGE_AT[i].load(Ordering::Relaxed);
    let mut old = 0u32;
    // SAFETY: a page of the own process that was committed when the trace began.
    page != 0 && unsafe { VirtualProtect(page, PAGE, PAGE_PROTECT[i].load(Ordering::Relaxed) | PAGE_GUARD, &mut old) } != 0
}

fn unguard(i: usize) {
    let page = PAGE_AT[i].load(Ordering::Relaxed);
    if page == 0 {
        return;
    }
    let mut old = 0u32;
    // SAFETY: as in `guard`.
    unsafe { VirtualProtect(page, PAGE, PAGE_PROTECT[i].load(Ordering::Relaxed), &mut old) };
}

/// Notes one access by the instruction at `rip` (no allocation, no lock: this runs in the exception handler).
fn note(rip: usize, at: usize, write: bool, rsp: usize) {
    for i in 0..SLOTS {
        let current = RIP[i].load(Ordering::Relaxed);
        let mine = if current == rip as u64 {
            true
        } else if current == 0 {
            match RIP[i].compare_exchange(0, rip as u64, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => {
                    FIRST[i].store(at as u64, Ordering::Relaxed);
                    // Return addresses into the title's code, from the stack above the faulting instruction.
                    let mut n = 0;
                    for k in 0..512 {
                        if n == CALLERS {
                            break;
                        }
                        // SAFETY: the faulting thread's own stack, which runs well above its stack pointer.
                        let v = unsafe { std::ptr::read_volatile((rsp + k * 8) as *const usize) };
                        if in_image(v) {
                            CALLER[i][n].store(v as u64, Ordering::Relaxed);
                            n += 1;
                        }
                    }
                    true
                }
                Err(other) => other == rip as u64,
            }
        } else {
            false
        };
        if mine {
            HITS[i].fetch_add(1, Ordering::Relaxed);
            if write {
                WROTE[i].store(true, Ordering::Relaxed);
            }
            return;
        }
    }
    OVERFLOW.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "system" fn on_fault(info: *mut ExceptionPointers) -> i32 {
    // SAFETY: the system passes the exception being dispatched.
    let (record, context) = unsafe { (&*(*info).record, (*info).context) };
    // SAFETY: CONTEXT fields at their x64 offsets.
    let eflags = unsafe { &mut *context.add(CTX_EFLAGS).cast::<u32>() };
    match record.code {
        GUARD_VIOLATION if record.parameters >= 2 => {
            let at = record.information[1];
            let Some(slot) = slot_of(at & !(PAGE - 1)) else { return CONTINUE_SEARCH };
            if ACTIVE.load(Ordering::Relaxed) {
                // SAFETY: as above.
                let (rip, rsp) = unsafe {
                    (*context.add(CTX_RIP).cast::<u64>() as usize, *context.add(CTX_RSP).cast::<u64>() as usize)
                };
                note(rip, at, record.information[0] == 1, rsp);
                STEPPING.with(|s| s.set(slot + 1));
                *eflags |= TRAP_FLAG;
            }
            CONTINUE_EXECUTION
        }
        SINGLE_STEP => {
            let slot = STEPPING.with(|s| s.replace(0));
            if slot == 0 {
                return CONTINUE_SEARCH;
            }
            *eflags &= !TRAP_FLAG;
            if ACTIVE.load(Ordering::Relaxed) && !guard(slot - 1) {
                REARMS_FAILED.fetch_add(1, Ordering::Relaxed);
            }
            CONTINUE_EXECUTION
        }
        _ => CONTINUE_SEARCH,
    }
}

/// With `LEONIDA_BODY_TRACE=1`: guards the bone records once the player is in the world, for `WINDOW`.
pub fn start() {
    if !std::env::var("LEONIDA_BODY_TRACE").is_ok_and(|v| v.trim() == "1") {
        return;
    }
    let spawned = std::thread::Builder::new().name("leonida-body-trace".into()).spawn(run);
    if let Err(why) = spawned {
        log(&format!("body trace: no thread: {why}"));
    }
}

fn run() {
    while super::position().is_none() {
        std::thread::sleep(Duration::from_secs(2));
    }
    std::thread::sleep(Duration::from_secs(20));
    let found = body_shape::found_records();
    let skeletons: Vec<(usize, usize)> = found.iter().map(|(a, b, _)| (*a, *b)).collect();
    // Only the pages of the changed bones' records: the rest of a skeleton may be read every frame.
    let mut pages: Vec<usize> = Vec::new();
    for (_, _, records) in &found {
        for &r in records {
            for p in [r & !(PAGE - 1), (r + 0x4F) & !(PAGE - 1)] {
                if !pages.contains(&p) {
                    pages.push(p);
                }
            }
        }
    }
    pages.truncate(PAGES);
    for (i, &p) in pages.iter().enumerate() {
        let mut info = Info::default();
        // SAFETY: VirtualQuery of the own process into a structure of its size.
        let known = unsafe { VirtualQuery(p, &mut info, std::mem::size_of::<Info>()) } != 0;
        if !known || info.state != 0x1000 || info.protect & PAGE_GUARD != 0 {
            continue;
        }
        PAGE_PROTECT[i].store(info.protect, Ordering::Relaxed);
        PAGE_AT[i].store(p, Ordering::Relaxed);
    }
    // SAFETY: the handler only notes accesses and guards our pages again.
    unsafe { AddVectoredExceptionHandler(1, on_fault) };
    ACTIVE.store(true, Ordering::Relaxed);
    let armed = (0..PAGES).filter(|&i| guard(i)).count();
    log(&format!(
        "body trace: {armed} pages guarded over {} bone record ranges ({:?}); {} s",
        skeletons.len(),
        skeletons.iter().map(|&(a, b)| format!("{a:#x}+{:#x}", b - a)).collect::<Vec<_>>(),
        WINDOW.as_secs()
    ));
    let began = std::time::Instant::now();
    let mut last = began;
    while began.elapsed() < WINDOW {
        std::thread::sleep(Duration::from_secs(2));
        let total: u64 = HITS.iter().map(|h| h.load(Ordering::Relaxed)).sum();
        // Read every frame: too many faults to keep up without slowing the title down.
        if total > 3_000_000 {
            log("body trace: over 3 million accesses, stopping early");
            break;
        }
        if last.elapsed() >= Duration::from_secs(30) {
            report("so far", &skeletons);
            last = std::time::Instant::now();
        }
    }
    ACTIVE.store(false, Ordering::Relaxed);
    for i in 0..PAGES {
        unguard(i);
    }
    report("done, guards removed", &skeletons);
}

fn report(when: &str, skeletons: &[(usize, usize)]) {
    let base = IMAGE_BASE.load(Ordering::Relaxed);
    let rva = |v: u64| {
        if in_image(v as usize) { format!("+{:#x}", v as usize - base) } else { format!("{v:#x}") }
    };
    let mut lines = Vec::new();
    for i in 0..SLOTS {
        let rip = RIP[i].load(Ordering::Relaxed);
        if rip == 0 {
            break;
        }
        let at = FIRST[i].load(Ordering::Relaxed) as usize;
        let place = skeletons
            .iter()
            .find(|&&(a, b)| a <= at && at < b)
            .map(|&(a, _)| {
                let off = at - a;
                format!("bone {} +{:#x}", off / 0x50, off % 0x50)
            })
            .unwrap_or_else(|| "outside the records".into());
        let callers: Vec<String> = CALLER[i]
            .iter()
            .map(|c| c.load(Ordering::Relaxed))
            .take_while(|&c| c != 0)
            .map(rva)
            .collect();
        lines.push(format!(
            "  {} x{} {} first {at:#x} ({place}) callers [{}]",
            rva(rip),
            HITS[i].load(Ordering::Relaxed),
            if WROTE[i].load(Ordering::Relaxed) { "write" } else { "read" },
            callers.join(" ")
        ));
    }
    log(&format!(
        "body trace {when}: {} instructions, {} overflow, {} re-guards failed\n{}",
        lines.len(),
        OVERFLOW.load(Ordering::Relaxed),
        REARMS_FAILED.load(Ordering::Relaxed),
        lines.join("\n")
    ));
}
