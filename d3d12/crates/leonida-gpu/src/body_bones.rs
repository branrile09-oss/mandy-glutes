//! richard glutes': breasts, cleavage and butt changed through the female skeleton's bones, in the skinning
//! matrices the title's character skinning programs (`CS_PedStandardSkinning_*`) read.
//!
//! What those programs read (their native code, 2026-12-03): descriptor table 0 entry 1 is a pool of 48-byte bone
//! matrices (three rows of four floats: a vertex `p` becomes `M p`, model space); table 1 entry 8 is a 96-byte
//! constant buffer whose word 14 is the character's first slot in that pool; a vertex's bone index goes through a
//! remap table to the bone's number in the skeleton, and its matrix is `pool[first + number]`. So a character's
//! whole skeleton sits from its first slot on, and every part drawn with it (body, clothes) reads the same bones.
//!
//! The change is made on the card, by a small program of ours recorded in front of each skinning dispatch: it reads
//! the first slot from the constant buffer and the bones from the pool as the dispatch will (host copies, after
//! the submission brought them up to date), so it sees what the title wrote however late. (Changing title memory
//! on the CPU when the list was recorded read old matrices and made the GPU's copies wrong: artifacts, 2026-12-03.)
//!
//! The bones and their rest (bind) positions come from a text file outside the repository, made from the title's
//! female skeleton (`LEONIDA_BODY_SKELETON`; lines `<number> <hash> <name> parent=<n> pos=<x>,<y>,<z>`); the
//! program is written with them in it. A bone's matrix `M` becomes `M X`, where `X` scales the rest pose about the
//! side's centre (the `BM_L/R_Breast` or `BM_L/R_Butt` rest position) and moves it (cleavage: the breasts toward
//! the middle), so the flesh weighted to those bones grows or moves and blends into the spine and pelvis.
//!
//! A character counts as using the female skeleton when its left and right breast bones sit about as far apart as
//! at rest and the left one sits on the rib bone it hangs from; other skeletons (the male one has 560 bones, in
//! another order) are left alone. A character's matrices are changed once each time the title writes them: the
//! changed left-breast word is kept in a buffer of ours, and a slot that still holds it is not changed again.
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

static ON: AtomicBool = AtomicBool::new(false);
/// Breasts, cleavage, butt: the menu's values, as f32 bits.
static VALUES: [AtomicU32; 3] = [const { AtomicU32::new(0x3F80_0000) }; 3];
static PASSES: AtomicU64 = AtomicU64::new(0);
static SEEN: AtomicU64 = AtomicU64::new(0);

/// What a value of 1 on a slider does: breasts and butt 30 % bigger (10 is 4 times the size), each breast 4 mm toward
/// the middle.
const SCALE_PER_STEP: f32 = 0.3;
const CLEAVAGE_PER_STEP: f32 = 0.004;
/// Slots the marks buffer covers (the pool had 895,654).
const MARKS: u64 = 1 << 21;

/// Turns it on or off and sets the three values (breasts, cleavage, butt; -1 to 10).
pub fn set(on: bool, breasts: f32, cleavage: f32, butt: f32) {
    for (slot, v) in VALUES.iter().zip([breasts, cleavage, butt]) {
        slot.store(v.to_bits(), Ordering::Relaxed);
    }
    ON.store(on, Ordering::Relaxed);
    if on && skeleton().is_none() {
        tracing::warn!("body bones: no skeleton (LEONIDA_BODY_SKELETON), nothing is changed");
    }
}

pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

fn value(i: usize) -> f32 {
    f32::from_bits(VALUES[i].load(Ordering::Relaxed))
}

struct Group {
    bones: Vec<usize>,
    centre: [f32; 3],
    /// +1 left (x > 0), -1 right.
    side: f32,
    breast: bool,
}

struct Skeleton {
    groups: Vec<Group>,
    /// Left and right breast, the rib bone they hang from, and their rest positions.
    left: (usize, [f32; 3]),
    right: (usize, [f32; 3]),
    rib: usize,
    highest: usize,
}

fn skeleton() -> Option<&'static Skeleton> {
    static SKELETON: OnceLock<Option<Skeleton>> = OnceLock::new();
    SKELETON.get_or_init(load).as_ref()
}

fn load() -> Option<Skeleton> {
    let path = std::env::var_os("LEONIDA_BODY_SKELETON")?;
    let text = std::fs::read_to_string(&path).ok()?;
    let mut bones: HashMap<String, (usize, [f32; 3])> = HashMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let mut words = line.split_whitespace();
        let (Some(n), Some(_hash), Some(name)) = (words.next(), words.next(), words.next()) else { continue };
        let Ok(n) = n.parse::<usize>() else { continue };
        let Some(pos) = words.find_map(|w| w.strip_prefix("pos=")) else { continue };
        let p: Vec<f32> = pos.split(',').filter_map(|v| v.parse().ok()).collect();
        if let [x, y, z] = p[..] {
            bones.insert(name.to_owned(), (n, [x, y, z]));
        }
    }
    let at = |name: &str| bones.get(name).copied();
    let group = |names: &[&str], centre: &str, side: f32, breast: bool| -> Option<Group> {
        Some(Group {
            bones: names.iter().map(|n| at(n).map(|b| b.0)).collect::<Option<Vec<_>>>()?,
            centre: at(centre)?.1,
            side,
            breast,
        })
    };
    let groups = vec![
        group(
            &["BM_L_Breast", "SEC_L_Full_Breast", "SEC_L_Mid_Breast", "BM_L_Bot_Breast", "BM_L_Top_Breast"],
            "BM_L_Breast",
            1.0,
            true,
        )?,
        group(
            &["BM_R_Breast", "SEC_R_Full_Breast", "SEC_R_Mid_Breast", "BM_R_Bot_Breast", "BM_R_Top_Breast"],
            "BM_R_Breast",
            -1.0,
            true,
        )?,
        group(&["BM_L_Butt", "MH_L_Butt"], "BM_L_Butt", 1.0, false)?,
        group(&["BM_R_Butt", "MH_R_Butt"], "BM_R_Butt", -1.0, false)?,
    ];
    let highest = groups.iter().flat_map(|g| g.bones.iter().copied()).max()?;
    let skeleton = Skeleton {
        left: at("BM_L_Breast")?,
        right: at("BM_R_Breast")?,
        rib: at("MH_RibMid")?.0,
        highest,
        groups,
    };
    tracing::info!(path = %std::path::Path::new(&path).display(), bones = bones.len(), "body bones: skeleton read");
    Some(skeleton)
}

/// The program, with the skeleton's bones written in.
fn source(s: &Skeleton) -> String {
    let v = |p: [f32; 3]| format!("float3({:.6}, {:.6}, {:.6})", p[0], p[1], p[2]);
    let mut groups = String::new();
    for g in &s.groups {
        let scale = if g.breast { "breasts" } else { "butt" };
        let shift = if g.breast { format!("float3({:.1} * -cleavage, 0, 0)", g.side) } else { "float3(0, 0, 0)".into() };
        let _ = writeln!(groups, "    {{");
        let _ = writeln!(groups, "        float3 moved = (1.0 - {scale}) * {} + {shift};", v(g.centre));
        for b in &g.bones {
            let _ = writeln!(groups, "        Change({b}u, {scale}, moved);");
        }
        let _ = writeln!(groups, "    }}");
    }
    let rest = ((s.left.1[0] - s.right.1[0]).powi(2) + (s.left.1[1] - s.right.1[1]).powi(2) + (s.left.1[2] - s.right.1[2]).powi(2)).sqrt();
    format!(
        r#"
#define RS "RootConstants(num32BitConstants=4, b0), SRV(t0), UAV(u0), UAV(u1)"
cbuffer Values : register(b0) {{ float breasts; float cleavage; float butt; uint count; }};
ByteAddressBuffer job : register(t0);
RWByteAddressBuffer pool : register(u0);
RWByteAddressBuffer marks : register(u1);
static uint first;
float3x4 Bone(uint b) {{
    uint a = (first + b) * 48u;
    return float3x4(asfloat(pool.Load4(a)), asfloat(pool.Load4(a + 16u)), asfloat(pool.Load4(a + 32u)));
}}
float3 At(float3x4 m, float3 p) {{ return mul(m, float4(p, 1.0)); }}
void Change(uint b, float scale, float3 moved) {{
    float3x4 m = Bone(b);
    float3x4 o;
    [unroll] for (uint r = 0u; r < 3u; r++) {{
        float3 row = m[r].xyz;
        o[r] = float4(row * scale, m[r].w + dot(row, moved));
    }}
    uint a = (first + b) * 48u;
    pool.Store4(a, asuint(o[0]));
    pool.Store4(a + 16u, asuint(o[1]));
    pool.Store4(a + 32u, asuint(o[2]));
}}
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void main() {{
    first = job.Load(56u);
    if (first + {highest}u >= count || first + {left}u >= {marks}u) return;
    float3x4 l = Bone({left}u);
    uint key = (first + {left}u) * 4u;
    if (marks.Load(key) == asuint(l[0].x)) return;
    float3 pl = At(l, {rl});
    float3 pr = At(Bone({right}u), {rr});
    float apart = distance(pl, pr);
    if (!(apart > {rest} * 0.6 && apart < {rest} * 1.6 && distance(pl, At(Bone({rib}u), {rl})) < 0.08)) return;
{groups}    marks.Store(key, pool.Load((first + {left}u) * 48u));
}}
"#,
        highest = s.highest,
        left = s.left.0,
        right = s.right.0,
        rib = s.rib,
        rl = v(s.left.1),
        rr = v(s.right.1),
        rest = rest,
        marks = MARKS,
    )
}

struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    marks: ID3D12Resource,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass() -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let s = skeleton()?;
        let host = crate::host::host()?;
        let text = source(s);
        let code = match crate::host::compile(&text, windows::core::s!("main"), windows::core::s!("cs_5_1")) {
            Ok(code) => code,
            Err(e) => {
                tracing::warn!(error = %e, "body bones: the program did not compile");
                return None;
            }
        };
        // SAFETY: plain object creation; the code lives through the calls and holds its root signature.
        let made = unsafe {
            (|| -> windows::core::Result<Pass> {
                let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &code)?;
                let pso: ID3D12PipelineState = host.device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })?;
                let mut marks: Option<ID3D12Resource> = None;
                host.device.CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                        Width: MARKS * 4,
                        Height: 1,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                        ..Default::default()
                    },
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut marks,
                )?;
                let marks = marks.ok_or_else(windows::core::Error::empty)?;
                Ok(Pass { root, pso, marks })
            })()
        };
        match made {
            Ok(pass) => {
                tracing::info!("body bones: the program is ready");
                Some(pass)
            }
            Err(e) => {
                tracing::warn!(error = %e, "body bones: the program could not be made");
                None
            }
        }
    })
    .as_ref()
}

/// Per pipeline: whether its program is a character skinning one.
fn is_skinning(pipeline: usize, name: impl FnOnce() -> Option<String>) -> bool {
    static KNOWN: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    *known
        .get_or_insert_with(HashMap::new)
        .entry(pipeline)
        .or_insert_with(|| name().is_some_and(|n| n.starts_with("CS_PedStandardSkinning")))
}

/// For a compute dispatch with its two descriptor tables: when it is a character skinning one, records our program
/// in front of it on `list`. True when something was recorded (the caller's root signature and pipeline are no
/// longer set on the list).
pub(crate) fn record(
    list: &crate::host::HostList,
    pipeline: usize,
    name: impl FnOnce() -> Option<String>,
    table0: u64,
    table1: u64,
) -> bool {
    if !is_skinning(pipeline, name) {
        return false;
    }
    SEEN.fetch_add(1, Ordering::Relaxed);
    report();
    let Some(pass) = pass() else { return false };
    let Some(crate::descriptor::View::Placed(_, _, desc)) = crate::descriptor::view(table0 + 32) else { return false };
    let (pool, count, stride) = (u64::from(desc[10]) | u64::from(desc[11]) << 32, u64::from(desc[6]), desc[7]);
    if stride != 48 || pool < 0x10000 || count == 0 {
        return false;
    }
    let Some(crate::descriptor::View::Constant(job, size)) = crate::descriptor::view(table1 + 8 * 32) else { return false };
    if size < 60 {
        return false;
    }
    let (Some(pool_copy), Some(job_copy)) = (crate::shadow::find(pool, count * 48), crate::shadow::find(job, u64::from(size)))
    else {
        return false;
    };
    let (pool_gpu, job_gpu) = (pool_copy.gpu(pool), job_copy.gpu(job));
    if pool_copy.span().0 > pool || job_copy.span().0 > job || pool_gpu < 0x10000 || job_gpu < 0x10000 {
        return false;
    }
    let values = [value(0), value(1), value(2)];
    let words = [
        (1.0 + SCALE_PER_STEP * values[0]).max(0.05).to_bits(),
        (CLEAVAGE_PER_STEP * values[1]).to_bits(),
        (1.0 + SCALE_PER_STEP * values[2]).max(0.05).to_bits(),
        count.min(u64::from(u32::MAX)) as u32,
    ];
    let l = &list.list;
    // SAFETY: an open list; our root signature, pipeline and buffer, and the host copies the dispatch reads (kept by
    // the list's own use of them).
    unsafe {
        l.ResourceBarrier(&[crate::indirect::full_wait()]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(&pass.pso);
        l.SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, job_gpu);
        l.SetComputeRootUnorderedAccessView(2, pool_gpu);
        l.SetComputeRootUnorderedAccessView(3, pass.marks.GetGPUVirtualAddress());
        l.Dispatch(1, 1, 1);
        l.ResourceBarrier(&[crate::indirect::full_wait()]);
    }
    PASSES.fetch_add(1, Ordering::Relaxed);
    true
}

/// A line every 10 seconds while on.
fn report() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed().as_secs() < 10) {
        return;
    }
    *last = Some(std::time::Instant::now());
    tracing::info!(
        skinning = SEEN.load(Ordering::Relaxed),
        passes = PASSES.load(Ordering::Relaxed),
        breasts = value(0),
        cleavage = value(1),
        butt = value(2),
        "body bones"
    );
}
