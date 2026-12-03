//! richard glutes': women's breast and butt shape, through the default transforms of the female skeletons'
//! bones.
//!
//! Found by hand on 2026-12-03: the
//! title keeps each skeleton's bone records in memory, 0x50 bytes each: rotation quaternion at +0x00, translation
//! (in the parent's frame) at +0x10, the bone's joaat hash at +0x1C, scale at +0x20, the parent index (u16) at
//! +0x46 and the bone's own index (u16) at +0x48. Two female skeletons hold the breast bones: the pedestrians'
//! (596 bones; Lucia's too: she changed only once this one did, 2026-12-03) and a second
//! one of 560 bones (whose is not known). A character copies these defaults when the title
//! builds her, so a change shows on characters built afterwards (driving away and back rebuilds Lucia), not on
//! one already on screen. Loading a save loads the skeletons again: the thread finds them again.
//!
//! The breast bone's frame: x is up, y points out of the chest, z across. The values here:
//! - size scales the whole breast; height, projection and width scale it along x, y and z;
//! - fullness scales `SEC_*_Full_Breast` (the breast's volume under the main bone), upper and lower fullness
//!   `BM_*_Top_Breast` and `BM_*_Bot_Breast`;
//! - cleavage moves each breast toward the middle, lift moves it up (centimetres, in the body's frame);
//! - butt scales `BM_*_Butt`.
use super::{joaat, log, mem};
use std::collections::HashMap;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

pub const TOGGLE: &str = "world.body";
pub const STORY: &str = "world.body_story";
pub const PEDS: &str = "world.body_peds";
/// Exact values (on) or multipliers (off).
pub const EXACT: &str = "world.body_exact";
/// Rebuild the characters now (an action), and the switches for what a rebuild covers.
pub const REFRESH: &str = "world.body_refresh";
pub const AUTO: &str = "world.body_auto";
pub const WITH_PLAYER: &str = "world.body_rebuild_player";
pub const WITH_COMPANION: &str = "world.body_rebuild_companion";
/// How long the values must stay still before a rebuild on change.
const SETTLE: Duration = Duration::from_millis(1500);

/// The menu's values: id, default, the step it is rounded to. The defaults are richard glutes' settings for Lucia of
/// 2026-12-03 (second set).
pub const VALUES: [(&str, f32, f32); 11] = [
    ("world.body_size", 2.0, 0.1),
    ("world.body_height", 1.2, 0.1),
    ("world.body_width", 1.2, 0.1),
    ("world.body_projection", 0.8, 0.1),
    ("world.body_fullness", 1.0, 0.1),
    ("world.body_upper", 1.0, 0.1),
    ("world.body_lower", 1.0, 0.1),
    ("world.body_cleavage", 5.0, 0.5),
    ("world.body_lift", 2.5, 0.5),
    ("world.body_butt", 1.7, 0.1),
    ("world.body_fit", 1.0, 0.1),
];

/// On from the start unless `LEONIDA_BODY_SHAPES=0`: the female skeletons are shaped as they stream in
/// (`streamed`), before the title builds anyone from them.
pub fn start_default() {
    leonida_hle::modules::dstorage::on_streamed(streamed);
    if std::env::var("LEONIDA_BODY_SHAPES").is_ok_and(|v| v.trim() == "0") {
        log("body shapes: off at start (LEONIDA_BODY_SHAPES=0)");
        return;
    }
    set_on(true);
}
const SIZE: usize = 0;
const HEIGHT: usize = 1;
const WIDTH: usize = 2;
const PROJECTION: usize = 3;
const FULLNESS: usize = 4;
const UPPER: usize = 5;
const LOWER: usize = 6;
const CLEAVAGE: usize = 7;
const LIFT: usize = 8;
const BUTT: usize = 9;
const FIT: usize = 10;

const RECORD: usize = 0x50;
const EVERY: Duration = Duration::from_millis(500);
/// The bones this changes, per side.
const BONES: [&str; 8] = [
    "BM_{}_Breast",
    "SEC_{}_Full_Breast",
    "BM_{}_Top_Breast",
    "BM_{}_Bot_Breast",
    "BM_{}_Butt",
    // Clothes fit: bones tops hang off around the breasts. A name without a side is one bone.
    "BM_Cleavage",
    "BM_{}_Spine4",
    "MH_{}_PecUpper",
];

static ON: AtomicBool = AtomicBool::new(false);
static FOR_STORY: AtomicBool = AtomicBool::new(false);
static FOR_PEDS: AtomicBool = AtomicBool::new(true);
static EXACT_ON: AtomicBool = AtomicBool::new(false);
static AUTO_ON: AtomicBool = AtomicBool::new(false);
static PLAYER_ON: AtomicBool = AtomicBool::new(true);
static COMPANION_ON: AtomicBool = AtomicBool::new(true);
static TARGET: [AtomicU32; 11] = {
    let mut t = [const { AtomicU32::new(0) }; 11];
    let mut i = 0;
    while i < 11 {
        t[i] = AtomicU32::new(VALUES[i].1.to_bits());
        i += 1;
    }
    t
};
/// Bumped on every change, so the thread writes again.
static GENERATION: AtomicU64 = AtomicU64::new(1);
static THREAD: Once = Once::new();

pub fn index(id: &str) -> Option<usize> {
    VALUES.iter().position(|(item, _, _)| *item == id)
}

pub fn step(index: usize) -> f32 {
    VALUES[index].2
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn flag(id: &str) -> Option<bool> {
    match id {
        STORY => Some(FOR_STORY.load(Ordering::Relaxed)),
        PEDS => Some(FOR_PEDS.load(Ordering::Relaxed)),
        EXACT => Some(EXACT_ON.load(Ordering::Relaxed)),
        AUTO => Some(AUTO_ON.load(Ordering::Relaxed)),
        WITH_PLAYER => Some(PLAYER_ON.load(Ordering::Relaxed)),
        WITH_COMPANION => Some(COMPANION_ON.load(Ordering::Relaxed)),
        _ => None,
    }
}

pub fn auto() -> bool {
    AUTO_ON.load(Ordering::Relaxed)
}

/// A rebuild of what the switches cover ([`super::Request::BodyRefresh`]).
pub fn refresh_request() -> super::Request {
    super::Request::BodyRefresh {
        peds: true,
        companion: COMPANION_ON.load(Ordering::Relaxed),
        player: PLAYER_ON.load(Ordering::Relaxed),
    }
}

pub fn set_flag(id: &str, on: bool) {
    match id {
        STORY => FOR_STORY.store(on, Ordering::Relaxed),
        PEDS => FOR_PEDS.store(on, Ordering::Relaxed),
        EXACT => EXACT_ON.store(on, Ordering::Relaxed),
        AUTO => return AUTO_ON.store(on, Ordering::Relaxed),
        WITH_PLAYER => return PLAYER_ON.store(on, Ordering::Relaxed),
        WITH_COMPANION => return COMPANION_ON.store(on, Ordering::Relaxed),
        _ => return,
    }
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn target(index: usize) -> f32 {
    f32::from_bits(TARGET[index].load(Ordering::Relaxed))
}

pub fn set_target(index: usize, value: f32) {
    TARGET[index].store(value.to_bits(), Ordering::Relaxed);
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
    GENERATION.fetch_add(1, Ordering::Relaxed);
    THREAD.call_once(|| {
        if let Err(why) = std::thread::Builder::new().name("leonida-body".into()).spawn(run) {
            log(&format!("body shapes: no thread: {why}"));
        }
    });
}

/// One bone record's default translation and scale, as the title had them.
#[derive(Clone, Copy)]
struct Original {
    translation: [f32; 3],
    scale: [f32; 3],
    /// The record's track flags (+0x40: rotation & 7, translation & 0x70; +0x41: scale & 7).
    flags: [u8; 2],
}

/// A record's track flags with the per-character tracks this shapes cleared. A bone whose scale (or translation)
/// track flag is set gets its own copy of that value when a character is made, so a change to the skeleton shows
/// only on characters made afterwards; with the flag clear, every character reads the skeleton's value each frame
/// (as the root does), so the shape is live on everyone. The main breast bones also lose the translation track,
/// for live cleavage and lift.
fn live_flags(pattern: &str, flags: [u8; 2]) -> [u8; 2] {
    let translation = if [BONES[0], BONES[5], BONES[6]].contains(&pattern) { 0x70 } else { 0 };
    [flags[0] & !translation, flags[1] & !7]
}

/// A female skeleton's record array found in memory, with the title's values of the bones this changes (read
/// when found, before anything is written: the same records show at several addresses).
struct Skeleton {
    start: usize,
    count: usize,
    /// Per changed bone: index, side (+1 left), its parent's rotation in the skeleton's frame, the title's values.
    bones: Vec<(usize, &'static str, f32, [f32; 4], Original)>,
}

fn run() {
    let mut skeletons: Vec<Skeleton> = Vec::new();
    // Loads are shaped as they stream in (`streamed`): memory is only looked through when a value changes.
    let mut written = GENERATION.load(Ordering::Relaxed);
    // When the values last changed and were written, for a rebuild once they have settled.
    let mut changed: Option<std::time::Instant> = None;
    loop {
        std::thread::sleep(EVERY);
        let generation = GENERATION.load(Ordering::Relaxed);
        if generation == written {
            if let Some(at) = changed
                && at.elapsed() >= SETTLE
            {
                changed = None;
                if AUTO_ON.load(Ordering::Relaxed) {
                    log("body shapes: values settled, asking for a rebuild");
                    super::ask(refresh_request());
                }
            }
            continue;
        }
        changed = Some(std::time::Instant::now());
        if skeletons.is_empty() || skeletons.iter().any(|s| !valid(s)) {
            skeletons = find();
        }
        let on = ON.load(Ordering::Relaxed);
        let mut n = 0;
        for s in &skeletons {
            n += if on && wanted(s.count) { apply(s) } else { restore(s) };
        }
        if on {
            log(&format!("body shapes: {n} bone records written ({})", summary()));
        } else {
            log(&format!("body shapes off: {n} bone records written back"));
        }
        written = generation;
    }
}

/// Whether the skeleton of `count` bones is to be shaped.
fn wanted(count: usize) -> bool {
    if count == 560 { FOR_STORY.load(Ordering::Relaxed) } else { FOR_PEDS.load(Ordering::Relaxed) }
}

/// Shapes the female skeletons in a streamed request's bytes, before the title has them (`start_default`).
pub fn streamed(buf: &mut [u8]) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let hash = joaat(&name(BONES[0], "L")).to_le_bytes();
    let hits: Vec<usize> = memchr::memmem::find_iter(buf, &hash).collect();
    if hits.is_empty() {
        return;
    }
    let base = buf.as_ptr() as usize;
    let mut done: Vec<(usize, usize)> = Vec::new();
    for hit in hits {
        let Some(record) = hit.checked_sub(0x1C) else { continue };
        if !(base + record).is_multiple_of(16) || done.iter().any(|&(a, b)| a <= record && record < b) {
            continue;
        }
        let (start, count, shape) = {
            let r = |at: usize, out: &mut [u8]| {
                at.checked_add(out.len()).and_then(|end| buf.get(at..end)).map(|s| out.copy_from_slice(s)).is_some()
            };
            let (Some(parent), Some(own)) = (u16_in(&r, record + 0x46), u16_in(&r, record + 0x48)) else { continue };
            if own == 0 || parent >= own || own > 1100 {
                continue;
            }
            let Some(s) = parse(&r, record, usize::from(own)) else { continue };
            // The whole record array is in these bytes (the record after the last is there and not one of it).
            if s.start + (s.count + 1) * RECORD > buf.len() {
                continue;
            }
            done.push((s.start, s.start + s.count * RECORD));
            if !wanted(s.count) {
                continue;
            }
            (s.start, s.count, shaped(&s))
        };
        for (b, t, sc, flags) in &shape {
            let at = start + b * RECORD;
            for (i, v) in t.iter().chain(sc.iter()).enumerate() {
                let off = at + if i < 3 { 0x10 + i * 4 } else { 0x20 + (i - 3) * 4 };
                buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }
            buf[at + 0x40..at + 0x42].copy_from_slice(flags);
        }
        static LOGGED: AtomicU32 = AtomicU32::new(0);
        if LOGGED.fetch_add(1, Ordering::Relaxed) < 20 {
            log(&format!("body shapes: a {count}-bone skeleton shaped as it streamed in ({} bones, {})", shape.len(), summary()));
        }
    }
}

fn summary() -> String {
    VALUES
        .iter()
        .enumerate()
        .map(|(i, (id, _, _))| format!("{} {:.1}", id.trim_start_matches("world.body_"), target(i)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Reads `out.len()` bytes at an address (or an offset of streamed bytes); false when they are not there.
type Read<'a> = &'a dyn Fn(usize, &mut [u8]) -> bool;

fn memory(at: usize, out: &mut [u8]) -> bool {
    mem::read(at, out)
}

fn f32s_in<const N: usize>(r: Read, at: usize) -> Option<[f32; N]> {
    let mut b = [0u8; 16];
    r(at, &mut b[..N * 4])
        .then(|| std::array::from_fn(|i| f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]])))
}

fn u16_in(r: Read, at: usize) -> Option<u16> {
    let mut b = [0u8; 2];
    r(at, &mut b).then(|| u16::from_le_bytes(b))
}

fn u32_in(r: Read, at: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    r(at, &mut b).then(|| u32::from_le_bytes(b))
}

fn write_f32s(at: usize, v: &[f32]) -> bool {
    let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
    mem::write(at, &bytes)
}

fn u16_at(at: usize) -> Option<u16> {
    u16_in(&memory, at)
}

fn u32_at(at: usize) -> Option<u32> {
    u32_in(&memory, at)
}

fn name(pattern: &str, side: &str) -> String {
    pattern.replace("{}", side)
}

/// Whether the skeleton's left breast record is still where it was.
fn valid(s: &Skeleton) -> bool {
    let Some(&(b, ..)) = s.bones.first() else { return false };
    let at = s.start + b * RECORD;
    u32_at(at + 0x1C) == Some(joaat(&name(BONES[0], "L"))) && u16_at(at + 0x48) == Some(b as u16)
}

/// The title's own values of the changed bones, per (skeleton bone count, bone): kept from the first time a
/// skeleton is seen, streamed in before it is shaped or in memory before anything is written, so a skeleton that
/// was shaped as it loaded is never taken for the title's.
static ORIGINALS: std::sync::Mutex<Option<HashMap<(usize, usize), Original>>> = std::sync::Mutex::new(None);

/// Reads the skeleton in memory whose record for bone `index` is at `record`.
fn read_skeleton(record: usize, index: usize) -> Option<Skeleton> {
    parse(&memory, record, index)
}

/// Reads the skeleton whose record for bone `index` is at `record`, through `r`.
fn parse(r: Read, record: usize, index: usize) -> Option<Skeleton> {
    let start = record.checked_sub(index * RECORD)?;
    let mut count = 0;
    while count < 1200 && u16_in(r, start + count * RECORD + 0x48) == Some(count as u16) {
        count += 1;
    }
    if count <= index {
        return None;
    }
    let mut by_hash = HashMap::new();
    let mut world: Vec<[f32; 4]> = Vec::with_capacity(count);
    let mut parents = Vec::with_capacity(count);
    for i in 0..count {
        let at = start + i * RECORD;
        let parent = usize::from(u16_in(r, at + 0x46)?);
        let q: [f32; 4] = f32s_in(r, at)?;
        let w = if parent >= i { q } else { quat_mul(world[parent], q) };
        by_hash.insert(u32_in(r, at + 0x1C)?, i);
        world.push(w);
        parents.push(parent);
    }
    let mut bones = Vec::new();
    for (side, letter) in [(1.0, "L"), (-1.0, "R")] {
        for pattern in BONES {
            if !pattern.contains("{}") && letter == "R" {
                continue;
            }
            let Some(&b) = by_hash.get(&joaat(&name(pattern, letter))) else { continue };
            let at = start + b * RECORD;
            let flags = {
                let mut f = [0u8; 2];
                if !r(at + 0x40, &mut f) {
                    return None;
                }
                f
            };
            let read = Original { translation: f32s_in(r, at + 0x10)?, scale: f32s_in(r, at + 0x20)?, flags };
            let original = {
                let mut known = ORIGINALS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                *known.get_or_insert_with(HashMap::new).entry((count, b)).or_insert(read)
            };
            let parent = if parents[b] < count { world[parents[b]] } else { [0.0, 0.0, 0.0, 1.0] };
            bones.push((b, pattern, side, parent, original));
        }
    }
    // The left breast first (`valid` looks at it).
    (bones.first().is_some_and(|b| b.1 == BONES[0] && b.2 > 0.0) && bones.len() >= 2).then_some(Skeleton {
        start,
        count,
        bones,
    })
}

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
    fn VirtualQuery(address: usize, info: *mut Info, length: usize) -> usize;
}

/// Looks through the process's committed read-write memory for the left breast's bone records: one skeleton per
/// record array found (the title's memory is mapped more than once, so the same records show at several
/// addresses; all are written).
fn find() -> Vec<Skeleton> {
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_READWRITE: u32 = 0x04;
    const CHUNK: usize = 16 << 20;
    let started = std::time::Instant::now();
    let hash = joaat(&name(BONES[0], "L")).to_le_bytes();
    let finder = memchr::memmem::Finder::new(&hash);
    let mut buf = vec![0u8; CHUNK + 16];
    let mut found: Vec<Skeleton> = Vec::new();
    let (mut at, mut looked) = (0usize, 0usize);
    let mut info = Info::default();
    // SAFETY: VirtualQuery of the own process into a structure of its size.
    while unsafe { VirtualQuery(at, &mut info, std::mem::size_of::<Info>()) } != 0 {
        let next = info.base.saturating_add(info.size);
        if info.state == MEM_COMMIT && info.protect == PAGE_READWRITE {
            let mut off = 0;
            while off < info.size {
                let len = (info.size - off).min(CHUNK + 16);
                let Some(chunk) = buf.get_mut(..len) else { break };
                if mem::read(info.base + off, chunk) {
                    looked += len;
                    for hit in finder.find_iter(chunk) {
                        let Some(record) = (info.base + off + hit).checked_sub(0x1C) else { continue };
                        if !record.is_multiple_of(16) || found.iter().any(|s| s.start <= record && record < s.start + s.count * RECORD) {
                            continue;
                        }
                        let (Some(parent), Some(own)) = (u16_at(record + 0x46), u16_at(record + 0x48)) else { continue };
                        if own == 0 || parent >= own || own > 1100 {
                            continue;
                        }
                        if let Some(s) = read_skeleton(record, usize::from(own)) {
                            found.push(s);
                        }
                    }
                }
                off += CHUNK;
            }
        }
        if next <= at || next >= 1 << 47 {
            break;
        }
        at = next;
    }
    let counts: Vec<usize> = found.iter().map(|s| s.count).collect();
    log(&format!(
        "body shapes: {} female skeleton record arrays found (bones {counts:?}) in {:.1} s ({} MiB looked at)",
        found.len(),
        started.elapsed().as_secs_f32(),
        looked >> 20
    ));
    found
}

/// Every female skeleton in memory: its record array (start, end) and its changed bones' records (`body_trace`).
pub(super) fn found_records() -> Vec<(usize, usize, Vec<usize>)> {
    find()
        .iter()
        .map(|s| (s.start, s.start + s.count * RECORD, s.bones.iter().map(|b| s.start + b.0 * RECORD).collect()))
        .collect()
}

fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let [vx, vy, vz] = v;
    let (tx, ty, tz) = (2.0 * (y * vz - z * vy), 2.0 * (z * vx - x * vz), 2.0 * (x * vy - y * vx));
    [vx + w * tx + y * tz - z * ty, vy + w * ty + z * tx - x * tz, vz + w * tz + x * ty - y * tx]
}

fn put(s: &Skeleton, b: usize, translation: [f32; 3], scale: [f32; 3], flags: [u8; 2]) -> bool {
    let at = s.start + b * RECORD;
    write_f32s(at + 0x10, &translation) && write_f32s(at + 0x20, &scale) && mem::write(at + 0x40, &flags)
}

/// Writes the asked shape into the skeleton's breast and butt bones, from the title's values; the records written.
///
/// Multipliers (the default): the breast's scale is size times height, projection and width, and every value
/// multiplies the title's. Exact values: height, projection and width are the breast's scale on its three axes as
/// they are (size is not used), and the other values are written as they are, not times the title's. Either way
/// each character's own body values still act on top of the skeleton's.
fn apply(s: &Skeleton) -> usize {
    shaped(s).into_iter().filter(|&(b, t, sc, flags)| put(s, b, t, sc, flags)).count()
}

/// The asked shape of the skeleton's changed bones: (bone, translation, scale, track flags), from the title's values.
fn shaped(s: &Skeleton) -> Vec<(usize, [f32; 3], [f32; 3], [u8; 2])> {
    let exact = EXACT_ON.load(Ordering::Relaxed);
    let size = if exact { 1.0 } else { target(SIZE) };
    let uniform = |v: f32| [v, v, v];
    // How much the breasts grew on each axis (height, projection, width), for the clothes fit.
    let fit = target(FIT);
    let grow = |v: f32| (v - 1.0).max(0.0);
    let (grow_h, grow_p, grow_w) =
        (grow(size * target(HEIGHT)), grow(size * target(PROJECTION)), grow(size * target(WIDTH)));
    let grow_all = (grow_h + grow_p + grow_w) / 3.0;
    let mut out = Vec::with_capacity(s.bones.len());
    for &(b, pattern, side, parent, o) in &s.bones {
        let (scale, moved) = match pattern {
            p if p == BONES[0] => (
                [size * target(HEIGHT), size * target(PROJECTION), size * target(WIDTH)],
                [-side * target(CLEAVAGE) / 100.0, 0.0, target(LIFT) / 100.0],
            ),
            p if p == BONES[1] => (uniform(target(FULLNESS)), [0.0; 3]),
            p if p == BONES[2] => (uniform(target(UPPER)), [0.0; 3]),
            p if p == BONES[3] => (uniform(target(LOWER)), [0.0; 3]),
            p if p == BONES[4] => (uniform(target(BUTT)), [0.0; 3]),
            // Between the breasts: forward with their projection, up with the lift, a little bigger.
            p if p == BONES[5] => (
                uniform(1.0 + fit * 0.5 * grow_all),
                [0.0, -fit * 0.035 * grow_p, fit * target(LIFT) / 100.0],
            ),
            // The ribcage's sides under the breasts: out with their width, forward with their projection.
            p if p == BONES[6] => (uniform(1.0), [side * fit * 0.02 * grow_w, -fit * 0.015 * grow_p, 0.0]),
            // The upper chest: a little bigger.
            _ => (uniform(1.0 + fit * 0.25 * grow_all), [0.0; 3]),
        };
        // The move is in the skeleton's frame (x across, z up); the record's translation is in the parent's.
        let [x, y, z, w] = parent;
        let local = rotate([-x, -y, -z, w], moved);
        let t = [o.translation[0] + local[0], o.translation[1] + local[1], o.translation[2] + local[2]];
        let sc = if exact { scale } else { [o.scale[0] * scale[0], o.scale[1] * scale[1], o.scale[2] * scale[2]] };
        out.push((b, t, sc, live_flags(pattern, o.flags)));
    }
    out
}

/// Writes the title's values back; the records written.
fn restore(s: &Skeleton) -> usize {
    s.bones.iter().filter(|&&(b, _, _, _, o)| put(s, b, o.translation, o.scale, o.flags)).count()
}
