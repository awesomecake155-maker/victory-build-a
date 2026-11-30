//! Rate-limited diagnostics for the water, boat and sky glitch hunt
//! (branch `test/diag-water`). On by default; `VICTORY_DIAG_WATER=0` turns
//! every line here off. Every line starts with `diag-water:` and carries
//! `frame`, the number of frames presented so far, so that what it tells of
//! can be matched to the moment a glitch was seen.
//!
//! - placed unordered (UAV) texture views the host does not mirror (what
//!   shaders write through them is lost): the texture's address and
//!   description, the shaders of the draws or dispatches whose tables
//!   reach the view, and per texture how often;
//! - draws and dispatches dropped for want of a host pipeline, per shader
//!   hashes and reason (untranslated, refused, being made, skipped);
//! - textures picked by index found changed after their upload;
//! - a window line every [`WINDOW`] frames when any of these counted, and
//!   a heartbeat every [`HEARTBEAT`] frames otherwise.
#![allow(dead_code)]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Frames between window lines that have something to tell.
const WINDOW: u64 = 60;
/// Frames between heartbeat lines when nothing was counted.
const HEARTBEAT: u64 = 600;
/// Distinct textures, texture and shader pairs, and drop keys said one by one.
const DISTINCT_TEXTURES: usize = 64;
const DISTINCT_PAIRS: usize = 256;
const DISTINCT_DROPS: usize = 64;
/// Shaders kept per lost texture.
const SHADERS_PER_TEXTURE: usize = 8;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_DIAG_WATER").is_none_or(|v| v != "0"))
}

/// Frames presented so far (set by [`tick`] at each present).
static FRAME: AtomicU64 = AtomicU64::new(0);

pub(crate) fn frame() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

thread_local! {
    /// While a draw's or dispatch's tables are walked: the stage's shader
    /// hash (pointer and length of a string the pipeline owns for at least
    /// that long) and whether it is a dispatch.
    static CONTEXT: Cell<(*const u8, usize, bool)> = const { Cell::new((std::ptr::null(), 0, false)) };
}

/// Clears [`CONTEXT`] when dropped.
pub(crate) struct Context(());

impl Drop for Context {
    fn drop(&mut self) {
        CONTEXT.set((std::ptr::null(), 0, false));
    }
}

/// Names `hash` (a shader stage of a draw, or of a dispatch: `compute`) as
/// the one whose tables are walked until the guard is dropped. `hash` must
/// outlive the guard.
pub(crate) fn enter(hash: &str, compute: bool) -> Context {
    CONTEXT.set((hash.as_ptr(), hash.len(), compute));
    Context(())
}

fn context() -> Option<(String, bool)> {
    let (at, len, compute) = CONTEXT.get();
    if at.is_null() {
        return None;
    }
    // SAFETY: set by `enter` from a live `&str`, cleared when its guard is
    // dropped, read on the same thread before that.
    let hash = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(at, len)) };
    Some((hash.to_owned(), compute))
}

fn context_text(c: &Option<(String, bool)>) -> String {
    match c {
        Some((hash, true)) => format!("compute {hash}"),
        Some((hash, false)) => format!("graphics {hash}"),
        None => "none (made outside a draw's table walk)".to_owned(),
    }
}

/// A D3D12 resource description in the title's words: dimension, width,
/// height, depth or array size, levels, DXGI format, layout (swizzle), flags.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Desc {
    pub(crate) dimension: u32,
    pub(crate) width: u64,
    pub(crate) height: u32,
    pub(crate) depth_or_array: u16,
    pub(crate) mips: u16,
    pub(crate) format: u32,
    pub(crate) layout: u32,
    pub(crate) flags: u32,
}

impl Desc {
    /// From the 14 words of a `D3D12_RESOURCE_DESC` as the title passes it.
    pub(crate) fn from_words(r: &[u32; 14]) -> Desc {
        Desc {
            dimension: r[0],
            width: u64::from(r[4]) | u64::from(r[5]) << 32,
            height: r[6],
            depth_or_array: r[7] as u16,
            mips: (r[7] >> 16) as u16,
            format: r[8],
            layout: r[11],
            flags: r[12],
        }
    }
}

impl std::fmt::Display for Desc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {}x{}x{} mips={} format={}({}) layout={:#x} flags={:#x}",
            dimension_name(self.dimension),
            self.width,
            self.height,
            self.depth_or_array,
            self.mips,
            self.format,
            format_name(self.format),
            self.layout,
            self.flags
        )
    }
}

pub(crate) fn dimension_name(d: u32) -> &'static str {
    match d {
        1 => "BUFFER",
        2 => "TEX1D",
        3 => "TEX2D",
        4 => "TEX3D",
        _ => "UNKNOWN",
    }
}

/// The DXGI formats this title is known to use, by name.
pub(crate) fn format_name(f: u32) -> &'static str {
    match f {
        0 => "UNKNOWN",
        1 => "R32G32B32A32_TYPELESS",
        2 => "R32G32B32A32_FLOAT",
        3 => "R32G32B32A32_UINT",
        9 => "R16G16B16A16_TYPELESS",
        10 => "R16G16B16A16_FLOAT",
        11 => "R16G16B16A16_UNORM",
        12 => "R16G16B16A16_UINT",
        13 => "R16G16B16A16_SNORM",
        15 => "R32G32_TYPELESS",
        16 => "R32G32_FLOAT",
        17 => "R32G32_UINT",
        23 => "R10G10B10A2_TYPELESS",
        24 => "R10G10B10A2_UNORM",
        25 => "R10G10B10A2_UINT",
        26 => "R11G11B10_FLOAT",
        27 => "R8G8B8A8_TYPELESS",
        28 => "R8G8B8A8_UNORM",
        29 => "R8G8B8A8_UNORM_SRGB",
        30 => "R8G8B8A8_UINT",
        31 => "R8G8B8A8_SNORM",
        33 => "R16G16_TYPELESS",
        34 => "R16G16_FLOAT",
        35 => "R16G16_UNORM",
        36 => "R16G16_UINT",
        37 => "R16G16_SNORM",
        39 => "R32_TYPELESS",
        40 => "D32_FLOAT",
        41 => "R32_FLOAT",
        42 => "R32_UINT",
        43 => "R32_SINT",
        44 => "R24G8_TYPELESS",
        45 => "D24_UNORM_S8_UINT",
        48 => "R8G8_TYPELESS",
        49 => "R8G8_UNORM",
        50 => "R8G8_UINT",
        53 => "R16_TYPELESS",
        54 => "R16_FLOAT",
        55 => "D16_UNORM",
        56 => "R16_UNORM",
        57 => "R16_UINT",
        60 => "R8_TYPELESS",
        61 => "R8_UNORM",
        62 => "R8_UINT",
        67 => "R9G9B9E5_SHAREDEXP",
        71 => "BC1_UNORM",
        72 => "BC1_UNORM_SRGB",
        74 => "BC2_UNORM",
        77 => "BC3_UNORM",
        78 => "BC3_UNORM_SRGB",
        80 => "BC4_UNORM",
        81 => "BC4_SNORM",
        83 => "BC5_UNORM",
        84 => "BC5_SNORM",
        87 => "B8G8R8A8_UNORM",
        91 => "B8G8R8A8_UNORM_SRGB",
        95 => "BC6H_UF16",
        96 => "BC6H_SF16",
        98 => "BC7_UNORM",
        99 => "BC7_UNORM_SRGB",
        _ => "?",
    }
}

// ---------------------------------------------------------------------------
// Placed unordered texture views not mirrored.

struct Lost {
    desc: Desc,
    view_format: u32,
    view_dimension: u32,
    first_frame: u64,
    last_frame: u64,
    /// Host views made null for it.
    made: u64,
    /// Draws and dispatches whose tables reach such a view of it.
    writes: u64,
    /// Up to [`SHADERS_PER_TEXTURE`] shaders seen with it, and how often.
    shaders: Vec<(String, u64)>,
}

static LOST: Mutex<BTreeMap<u64, Lost>> = Mutex::new(BTreeMap::new());
static LOST_ANY: AtomicBool = AtomicBool::new(false);
static LOST_PAIRS: Mutex<BTreeMap<(u64, String), ()>> = Mutex::new(BTreeMap::new());
/// Since the start: host views made null; draws or dispatches reaching one.
static LOST_MADE: AtomicU64 = AtomicU64::new(0);
static LOST_WRITES: AtomicU64 = AtomicU64::new(0);

fn note_shader(lost: &mut Lost, address: u64, c: &Option<(String, bool)>, what: &str) {
    let shader = context_text(c);
    if let Some(entry) = lost.shaders.iter_mut().find(|(s, _)| *s == shader) {
        entry.1 += 1;
    } else if lost.shaders.len() < SHADERS_PER_TEXTURE {
        lost.shaders.push((shader.clone(), 1));
    }
    let mut pairs = LOST_PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    if pairs.len() < DISTINCT_PAIRS && pairs.insert((address, shader.clone()), ()).is_none() {
        tracing::warn!(
            frame = frame(),
            address = format_args!("{address:#x}"),
            shader = %shader,
            how = what,
            texture = %lost.desc,
            "diag-water: lost placed UAV texture used by shader"
        );
    }
}

/// A host view of a texture the title placed itself, viewed for unordered
/// access, made null: its description (`resource`) and the view's words.
pub(crate) fn lost_placed_made(address: u64, resource: &[u32; 14], view: &[u32; 16]) {
    if !on() {
        return;
    }
    LOST_MADE.fetch_add(1, Ordering::Relaxed);
    LOST_ANY.store(true, Ordering::Relaxed);
    let c = context();
    let frame = frame();
    let mut lost = LOST.lock().unwrap_or_else(|e| e.into_inner());
    let new = !lost.contains_key(&address);
    if new && lost.len() >= DISTINCT_TEXTURES * 4 {
        // Bounded: counted, not kept.
        return;
    }
    let entry = lost.entry(address).or_insert_with(|| Lost {
        desc: Desc::from_words(resource),
        view_format: view[0],
        view_dimension: view[1],
        first_frame: frame,
        last_frame: frame,
        made: 0,
        writes: 0,
        shaders: Vec::new(),
    });
    entry.made += 1;
    entry.last_frame = frame;
    if new && lost.len() <= DISTINCT_TEXTURES {
        let entry = &lost[&address];
        let d = entry.desc;
        tracing::warn!(
            frame,
            address = format_args!("{address:#x}"),
            dimension = dimension_name(d.dimension),
            width = d.width,
            height = d.height,
            depth_or_array = d.depth_or_array,
            mips = d.mips,
            format = d.format,
            format_name = format_name(d.format),
            layout = format_args!("{:#x}", d.layout),
            flags = format_args!("{:#x}", d.flags),
            view_format = entry.view_format,
            view_format_name = format_name(entry.view_format),
            view_dimension = entry.view_dimension,
            view_words = ?&view[..10],
            shader = %context_text(&c),
            distinct = lost.len(),
            "diag-water: lost placed UAV texture (writes through it are dropped)"
        );
    }
    let entry = lost.get_mut(&address).expect("just inserted");
    note_shader(entry, address, &c, "view made");
}

/// A draw's or dispatch's table reaches a placed unordered texture view at
/// `address`: counted if that texture's host views are made null.
pub(crate) fn lost_placed_reached(address: u64) {
    if !LOST_ANY.load(Ordering::Relaxed) || !on() {
        return;
    }
    let mut lost = LOST.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entry) = lost.get_mut(&address) else {
        return;
    };
    LOST_WRITES.fetch_add(1, Ordering::Relaxed);
    entry.writes += 1;
    entry.last_frame = frame();
    let c = context();
    note_shader(entry, address, &c, "table entry of a draw/dispatch");
}

// ---------------------------------------------------------------------------
// Draws and dispatches dropped for want of a host pipeline.

#[derive(Default)]
struct DropCount {
    total: u64,
    window: u64,
}

static DROPS: Mutex<BTreeMap<(String, &'static str), DropCount>> = Mutex::new(BTreeMap::new());
static DROPS_ALL: AtomicU64 = AtomicU64::new(0);

/// A draw or dispatch of the pipeline of shaders `hashes` dropped, `why`.
pub(crate) fn dropped(hashes: String, why: &'static str, compute: bool) {
    if !on() {
        return;
    }
    DROPS_ALL.fetch_add(1, Ordering::Relaxed);
    let mut drops = DROPS.lock().unwrap_or_else(|e| e.into_inner());
    let distinct = drops.len();
    let key = (hashes, why);
    if !drops.contains_key(&key) {
        if distinct >= DISTINCT_DROPS * 4 {
            return;
        }
        if distinct < DISTINCT_DROPS {
            tracing::warn!(
                frame = frame(),
                shaders = %key.0,
                why,
                kind = if compute { "dispatch" } else { "draw" },
                "diag-water: draws of a pipeline dropped (first of this pipeline)"
            );
        }
    }
    let d = drops.entry(key).or_default();
    d.total += 1;
    d.window += 1;
}

/// A pipeline that failed: `what` (untranslated, refused, not implemented),
/// its shader(s), stage, and the error.
pub(crate) fn pipeline_failed(what: &'static str, shaders: &str, stage: &str, error: &str) {
    if !on() {
        return;
    }
    tracing::warn!(
        frame = frame(),
        what,
        shaders,
        stage,
        error,
        "diag-water: pipeline failed"
    );
}

// ---------------------------------------------------------------------------
// Textures picked by index found changed after their upload.

static CHANGED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn texture_changed() {
    CHANGED.fetch_add(1, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// The window line.

static LAST: Mutex<(u64, [u64; 4])> = Mutex::new((0, [0; 4]));

/// At each present: `frame` presented so far.
pub(crate) fn tick(frame: u64) {
    FRAME.store(frame, Ordering::Relaxed);
    if !on() || !frame.is_multiple_of(WINDOW) {
        return;
    }
    let now = [
        LOST_MADE.load(Ordering::Relaxed),
        LOST_WRITES.load(Ordering::Relaxed),
        DROPS_ALL.load(Ordering::Relaxed),
        CHANGED.load(Ordering::Relaxed),
    ];
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let delta: Vec<u64> = now.iter().zip(last.1.iter()).map(|(n, l)| n - l).collect();
    let any = delta.iter().any(|&d| d > 0);
    if !any && !frame.is_multiple_of(HEARTBEAT) {
        return;
    }
    let from = last.0;
    *last = (frame, now);
    drop(last);
    // The pipelines whose draws were dropped in this window, most first.
    let mut top = String::new();
    {
        let mut drops = DROPS.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<(&(String, &'static str), u64, u64)> = drops
            .iter()
            .filter(|(_, d)| d.window > 0)
            .map(|(k, d)| (k, d.window, d.total))
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.1));
        for (k, window, total) in list.iter().take(8) {
            let _ = write!(top, "[{} {}: {window} (total {total})] ", k.0, k.1);
        }
        drops.values_mut().for_each(|d| d.window = 0);
    }
    // The lost textures seen in this window, by total, most first.
    let mut lost_top = String::new();
    {
        let lost = LOST.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<(&u64, &Lost)> =
            lost.iter().filter(|(_, l)| l.last_frame > from).collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.1.writes + a.1.made));
        for (address, l) in list.iter().take(6) {
            let shaders: Vec<String> = l.shaders.iter().map(|(s, n)| format!("{s} x{n}")).collect();
            let _ = write!(
                lost_top,
                "[{address:#x} {} {}x{} made {} reached {} by {}] ",
                format_name(l.desc.format),
                l.desc.width,
                l.desc.height,
                l.made,
                l.writes,
                shaders.join(", ")
            );
        }
    }
    tracing::warn!(
        frame,
        since_frame = from,
        lost_uav_views_made = delta[0],
        lost_uav_reached_by_draws = delta[1],
        draws_dropped_no_pipeline = delta[2],
        textures_changed_after_upload = delta[3],
        dropped_top = %top.trim_end(),
        lost_top = %lost_top.trim_end(),
        "diag-water: window"
    );
}
