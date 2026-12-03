//! richard glutes': what the title's character morph and skinning programs are given.
//!
//! `LEONIDA_MORPH_PROBE=<fragment>[,<fragment>...]` (fragments of the programs' own names, such as
//! `Morphable,BlendShapes,PedStandardSkinning`) writes, for each dispatch of a program whose name holds one, its
//! root arguments and the first bytes they point at: root constants in full, each root view's buffer and its
//! first [`VIEW_BYTES`], and for each descriptor table its first [`TABLE_ENTRIES`] views as the runtime keeps them
//! (`crate::descriptor::view`: constant buffers, buffers, placed memory) with the first bytes of each.
//! A program is written for its first [`FIRST`] dispatches and then every [`EVERY`]th, to
//! `LEONIDA_MORPH_PROBE_FILE` (default `%TEMP%\leonida-morph-probe.txt`), up to [`MOST`] bytes. Read on the CPU when
//! the list is recorded: what the GPU writes later is not in it. Local use only (addresses and the title's data).
use super::Root;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::{Mutex, OnceLock};

const VIEW_BYTES: usize = 256;
const TABLE_ENTRIES: usize = 16;
/// What is dumped of a constant buffer at most.
const BIG_BYTES: usize = 1024;
const FIRST: u64 = 24;
const EVERY: u64 = 600;
const MOST: u64 = 200 << 20;

struct Probe {
    fragments: Vec<String>,
    file: Mutex<Option<std::fs::File>>,
    /// Per pipeline: its program's name when it is one of ours, and how many of its dispatches were seen.
    seen: Mutex<HashMap<usize, (Option<String>, u64)>>,
    written: std::sync::atomic::AtomicU64,
    started: std::time::Instant,
}

fn probe() -> Option<&'static Probe> {
    static PROBE: OnceLock<Option<Probe>> = OnceLock::new();
    PROBE
        .get_or_init(|| {
            let wanted = std::env::var("LEONIDA_MORPH_PROBE").ok()?;
            let fragments: Vec<String> = wanted.split(',').map(|f| f.trim().to_owned()).filter(|f| !f.is_empty()).collect();
            if fragments.is_empty() {
                return None;
            }
            let path = std::env::var_os("LEONIDA_MORPH_PROBE_FILE")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::env::temp_dir().join("leonida-morph-probe.txt"));
            let file = std::fs::File::create(&path).ok();
            tracing::info!(path = %path.display(), ?fragments, opened = file.is_some(), "morph probe");
            Some(Probe {
                fragments,
                file: Mutex::new(file),
                seen: Mutex::new(HashMap::new()),
                written: std::sync::atomic::AtomicU64::new(0),
                started: std::time::Instant::now(),
            })
        })
        .as_ref()
}

fn read(at: u64, len: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if at < 0x10000 {
        return None;
    }
    let mut out = vec![0u8; len];
    let mut done = 0;
    // SAFETY: a read of the own process into a buffer of `len` bytes; the kernel checks the source.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as usize as *const _, out.as_mut_ptr().cast(), len, &mut done) };
    (ok != 0 && done == len).then_some(out)
}

fn dump(text: &mut String, at: u64, len: usize) {
    match read(at, len) {
        Some(bytes) => {
            for (i, word) in bytes.chunks_exact(4).enumerate() {
                if i % 8 == 0 {
                    let _ = write!(text, "\n      +{:03x}:", i * 4);
                }
                let _ = write!(text, " {:08x}", u32::from_le_bytes([word[0], word[1], word[2], word[3]]));
            }
        }
        None => text.push_str(" (not readable)"),
    }
}

/// Called for every dispatch after its roots are bound: writes it when its program is one asked for.
pub(super) fn dispatch(
    pipeline: usize,
    container: impl FnOnce() -> Option<String>,
    roots: &[Root],
    groups: [u32; 3],
    heap_start: u64,
    user: &[u32],
) {
    let Some(probe) = probe() else { return };
    if probe.written.load(std::sync::atomic::Ordering::Relaxed) > MOST {
        return;
    }
    let (name, n) = {
        let mut seen = probe.seen.lock().unwrap_or_else(|e| e.into_inner());
        let entry = seen.entry(pipeline).or_insert_with(|| {
            let name = container().filter(|name| probe.fragments.iter().any(|f| name.contains(f.as_str())));
            (name, 0)
        });
        entry.1 += 1;
        (entry.0.clone(), entry.1)
    };
    let Some(name) = name else { return };
    if n > FIRST && !n.is_multiple_of(EVERY) {
        return;
    }
    let [x, y, z] = groups;
    let mut text = format!(
        "== {:.3} s {name} pipeline {pipeline:#x} dispatch {n} groups {x}x{y}x{z}\n",
        probe.started.elapsed().as_secs_f64()
    );
    for (slot, root) in roots.iter().enumerate() {
        match root {
            Root::None => {}
            Root::Constants(v) => {
                let _ = write!(text, "  {slot} constants ({}):", v.len());
                for word in v {
                    let _ = write!(text, " {word:08x}");
                }
                text.push('\n');
            }
            Root::View(a) => {
                let _ = write!(text, "  {slot} view {a:#x}");
                if let Some((start, len)) = crate::shadow::extent(*a) {
                    let _ = write!(text, " (buffer {start:#x}+{len:#x})");
                }
                dump(&mut text, *a, VIEW_BYTES);
                text.push('\n');
            }
            Root::Table(a) => {
                let _ = write!(text, "  {slot} table {a:#x}\n");
                for entry in 0..TABLE_ENTRIES as u64 {
                    let handle = a + entry * 32;
                    let _ = write!(text, "    [{entry}]");
                    match crate::descriptor::view(handle) {
                        None => match crate::descriptor::record_at(handle) {
                            Some(words) => {
                                let _ = write!(text, " record {words:08x?} (no view)");
                            }
                            None => text.push_str(" (empty)"),
                        },
                        Some(crate::descriptor::View::Constant(at, size)) => {
                            let _ = write!(text, " constants {at:#x} {size} bytes");
                            dump(&mut text, at, (size as usize).clamp(4, BIG_BYTES) & !3);
                        }
                        Some(crate::descriptor::View::Placed(unordered, _, desc)) => {
                            let at = u64::from(desc[10]) | u64::from(desc[11]) << 32;
                            let _ = write!(text, " placed{} {at:#x} desc {:08x?}", if unordered { " uav" } else { "" }, &desc[..10]);
                            dump(&mut text, at, VIEW_BYTES);
                        }
                        Some(crate::descriptor::View::Shader(r, desc) | crate::descriptor::View::Unordered(r, _, desc)) => {
                            match crate::resource::buffer_bytes(r as crate::object::This) {
                                Some((ptr, len)) => {
                                    let _ = write!(text, " buffer {len} bytes desc {desc:08x?}");
                                    dump(&mut text, ptr as u64, (len as usize).clamp(4, VIEW_BYTES) & !3);
                                }
                                None => text.push_str(" texture"),
                            }
                        }
                        Some(_) => text.push_str(" sampler"),
                    }
                    text.push('\n');
                }
            }
        }
    }
    if name.contains("PedStandardSkinning") {
        skinning_job(&mut text, roots, heap_start, user);
    }
    probe.written.fetch_add(text.len() as u64, std::sync::atomic::Ordering::Relaxed);
    if let Some(file) = probe.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = file.write_all(text.as_bytes());
    }
}

/// A skinning dispatch's job: the constant buffer's words 12-17 (remap start, flags, pool start, bone
/// count), the remap entries from there (table 0 entry 2, u32 each), and for each the pool slot it names.
fn skinning_job(text: &mut String, roots: &[Root], heap_start: u64, user: &[u32]) {
    let table = |slot: usize| match roots.get(slot) {
        Some(Root::Table(a)) => *a,
        _ => 0,
    };
    let (t0, t1) = (table(0), table(1));
    if t0 == 0 || t1 == 0 {
        return;
    }
    let Some(crate::descriptor::View::Constant(cb, _)) = crate::descriptor::view(t1 + 8 * 32) else { return };
    let Some(words) = read(cb, 96) else { return };
    let w = |i: usize| u32::from_le_bytes([words[i * 4], words[i * 4 + 1], words[i * 4 + 2], words[i * 4 + 3]]);
    let (remap_at, flags, first, bones) = (w(12), w(13), w(14), w(15));
    let _ = write!(text, "  job: remap {remap_at:#x} flags {flags:#x} first {first:#x} bones {bones:#x} w16 {:#x} w17 {:#x}", w(16), w(17));
    let _ = write!(text, "\n  heap {heap_start:#x} user {user:x?}");
    // The remap: the view at heap index w17 (the native program loads it from its heap pointer plus w17 * 32).
    let handle = heap_start + u64::from(w(17)) * 32;
    let (base, format, first_element) = match crate::descriptor::view(handle) {
        Some(crate::descriptor::View::Shader(r, desc) | crate::descriptor::View::Unordered(r, _, desc)) => {
            let fe = desc.map_or(0, |d| u64::from(d[4]) | u64::from(d[5]) << 32);
            (crate::resource::buffer_bytes(r as crate::object::This).map(|(p, _)| p as u64), desc.map_or(0, |d| d[0]), fe)
        }
        Some(crate::descriptor::View::Placed(_, _, desc)) => {
            (Some(u64::from(desc[10]) | u64::from(desc[11]) << 32), desc[0], u64::from(desc[4]) | u64::from(desc[5]) << 32)
        }
        other => {
            let _ = write!(text, "\n  remap view at {handle:#x}: {other:?}");
            (None, 0, 0)
        }
    };
    if let Some(base) = base {
        let size: u64 = match format {
            56..=60 => 2,
            61..=65 => 1,
            _ => 4,
        };
        let at = base + (first_element + u64::from(remap_at)) * size;
        let n = 160u64;
        if let Some(bytes) = read(at, (n * size) as usize) {
            let _ = write!(text, "\n  remap format {format} first element {first_element:#x} entries:");
            for e in bytes.chunks_exact(size as usize) {
                let v = match size {
                    1 => u32::from(e[0]),
                    2 => u32::from(u16::from_le_bytes([e[0], e[1]])),
                    _ => u32::from_le_bytes([e[0], e[1], e[2], e[3]]),
                };
                let _ = write!(text, " {v:x}");
            }
        }
    }
    let Some(crate::descriptor::View::Shader(r, _) | crate::descriptor::View::Unordered(r, _, _)) =
        crate::descriptor::view(t0 + 2 * 32)
    else {
        text.push_str(" (remap not a buffer)\n");
        return;
    };
    let Some((ptr, len)) = crate::resource::buffer_bytes(r as crate::object::This) else {
        text.push_str(" (remap not readable)\n");
        return;
    };
    let n = (bones as u64).min(256);
    let start = u64::from(remap_at) * 4;
    if start + n * 4 > len {
        let _ = writeln!(text, " (remap past the buffer: {len} bytes)");
        return;
    }
    let Some(entries) = read(ptr as u64 + start, (n * 4) as usize) else { return };
    text.push_str("\n  remap:");
    for e in entries.chunks_exact(4) {
        let _ = write!(text, " {:x}", u32::from_le_bytes([e[0], e[1], e[2], e[3]]));
    }
    // The remap header just before (one word) and the entity matrix of the job's character (table 1 entry 6).
    if start >= 4
        && let Some(h) = read(ptr as u64 + start - 4, 4)
    {
        let _ = write!(text, "\n  remap word before: {:x}", u32::from_le_bytes([h[0], h[1], h[2], h[3]]));
    }
    if let Some(crate::descriptor::View::Constant(ent, _)) = crate::descriptor::view(t1 + 6 * 32)
        && let Some(m) = read(ent + 0xc0, 16)
    {
        let f = |i: usize| f32::from_le_bytes([m[i * 4], m[i * 4 + 1], m[i * 4 + 2], m[i * 4 + 3]]);
        let _ = write!(text, "\n  character at {:.2} {:.2} {:.2}", f(0), f(1), f(2));
    }
    text.push('\n');
}
