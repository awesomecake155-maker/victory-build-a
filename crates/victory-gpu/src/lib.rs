//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

#[cfg(windows)]
mod ambient;
#[cfg(all(windows, feature = "diagnostics"))]
mod capture;
pub mod console;
#[cfg(all(windows, feature = "diagnostics"))]
mod copystat;
#[cfg(all(windows, feature = "diagnostics"))]
mod faultbook;
#[cfg(windows)]
mod cores;
pub mod descriptor;
pub mod device;
#[cfg(windows)]
mod draw;
pub mod dxgi;
pub mod fence;
pub mod frame;
#[cfg(all(windows, feature = "diagnostics"))]
mod book;
#[cfg(windows)]
mod dxc;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod indirect;
#[cfg(windows)]
mod inplace;
#[cfg(windows)]
mod port;
#[cfg(windows)]
mod port_journal;
#[cfg(windows)]
mod land;
pub mod list;
pub mod object;
pub mod pipeline;
#[cfg(windows)]
mod picked;
#[cfg(windows)]
mod pool;
#[cfg(all(windows, feature = "diagnostics"))]
mod popwatch;
#[cfg(windows)]
mod primitive;
pub mod query;
pub mod queue;
#[cfg(windows)]
mod render_fps;
#[cfg(all(windows, feature = "diagnostics"))]
pub mod replay;
pub mod resource;
pub mod root;
#[cfg(windows)]
mod safecopy;
#[cfg(windows)]
mod sampler;
#[cfg(windows)]
pub mod shader_cache;
#[cfg(windows)]
mod memory;
#[cfg(windows)]
mod shadow;
#[cfg(windows)]
mod tiles;
pub mod signature;
mod switch;
#[cfg(all(windows, feature = "diagnostics"))]
mod ab;
#[cfg(windows)]
mod tdr;
#[cfg(windows)]
mod texture;
pub mod timeline;
#[cfg(windows)]
pub mod titlewrite;
#[cfg(windows)]
mod upload;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
mod texback;
mod diag_water;

/// Which allocator our own blocks come from when built with `mimalloc`:
/// mimalloc, whose threads each keep free blocks of their own (the default),
/// or the system's process heap (`VICTORY_HEAP=system` or `WHIPLASH_HEAP=system`).
/// Decided once at the first allocation without allocating by reading the
/// environment into the stack, so every block always returns to the allocator
/// that made it.
#[cfg(feature = "mimalloc")]
#[inline]
fn use_mimalloc() -> bool {
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
        static WHICH: AtomicU8 = AtomicU8::new(0);
        match WHICH.load(Relaxed) {
            1 => false,
            2 => true,
            _ => {
                #[link(name = "kernel32")]
                unsafe extern "system" {
                    fn GetEnvironmentVariableW(
                        name: *const u16,
                        buffer: *mut u16,
                        size: u32,
                    ) -> u32;
                }
                const VICTORY: [u16; 13] = {
                    let text = b"VICTORY_HEAP\0";
                    let mut wide = [0u16; 13];
                    let mut i = 0;
                    while i < text.len() {
                        wide[i] = text[i] as u16;
                        i += 1;
                    }
                    wide
                };
                const WHIPLASH: [u16; 14] = {
                    let text = b"WHIPLASH_HEAP\0";
                    let mut wide = [0u16; 14];
                    let mut i = 0;
                    while i < text.len() {
                        wide[i] = text[i] as u16;
                        i += 1;
                    }
                    wide
                };
                fn env_is_system(name: &[u16]) -> bool {
                    let mut value = [0u16; 16];
                    // SAFETY: a NUL-terminated name, a stack buffer of ours and its length.
                    let n = unsafe {
                        GetEnvironmentVariableW(name.as_ptr(), value.as_mut_ptr(), value.len() as u32)
                    } as usize;
                    n == 6
                        && value[..6]
                            .iter()
                            .zip(b"system")
                            .all(|(&w, &b)| w == u16::from(b))
                }
                let system = env_is_system(&VICTORY) || env_is_system(&WHIPLASH);
                // Threads racing here read the same process environment.
                WHICH.store(if system { 1 } else { 2 }, Relaxed);
                !system
            }
        }
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Allocator delegating permanently to `mimalloc::MiMalloc` or
/// `std::alloc::System` based on [`use_mimalloc`].
#[cfg(feature = "mimalloc")]
pub(crate) struct SwitchAlloc;

// SAFETY: every call forwards unchanged to one fixed allocator chosen once for
// the lifetime of the process by `use_mimalloc()`.
#[cfg(feature = "mimalloc")]
unsafe impl std::alloc::GlobalAlloc for SwitchAlloc {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        if use_mimalloc() {
            // SAFETY: caller's contract passed on.
            unsafe { mimalloc::MiMalloc.alloc(layout) }
        } else {
            // SAFETY: caller's contract passed on.
            unsafe { std::alloc::System.alloc(layout) }
        }
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        if use_mimalloc() {
            // SAFETY: caller's contract passed on.
            unsafe { mimalloc::MiMalloc.alloc_zeroed(layout) }
        } else {
            // SAFETY: caller's contract passed on.
            unsafe { std::alloc::System.alloc_zeroed(layout) }
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        if use_mimalloc() {
            // SAFETY: caller's contract passed on.
            unsafe { mimalloc::MiMalloc.dealloc(ptr, layout) };
        } else {
            // SAFETY: caller's contract passed on.
            unsafe { std::alloc::System.dealloc(ptr, layout) };
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        if use_mimalloc() {
            // SAFETY: caller's contract passed on.
            unsafe { mimalloc::MiMalloc.realloc(ptr, layout, new_size) }
        } else {
            // SAFETY: caller's contract passed on.
            unsafe { std::alloc::System.realloc(ptr, layout, new_size) }
        }
    }
}

/// Release builds with the `mimalloc` feature: the Rust side allocates through
/// mimalloc by default (`VICTORY_HEAP=system` or `WHIPLASH_HEAP=system` restores
/// the process heap). Diagnostics builds count every block through `copystat`'s
/// allocator, which wraps `SwitchAlloc` too.
#[cfg(all(feature = "mimalloc", not(all(windows, feature = "diagnostics"))))]
#[global_allocator]
static HEAP: SwitchAlloc = SwitchAlloc;

#[cfg(windows)]
pub use host::on_failure;

/// Whether `switch` is on now, if it is one of those `VICTORY_AB` turns on and
/// off while the title runs (`ab`).
#[cfg(all(windows, feature = "diagnostics"))]
pub fn switched(switch: &str) -> Option<bool> {
    ab::pick(switch)
}

/// What the frame is at (`copystat::phase`), for the sampling profiler.
#[cfg(all(windows, feature = "diagnostics"))]
pub fn frame_phase() -> u32 {
    copystat::phase()
}
#[cfg(windows)]
pub use host::set_title_dir;
#[cfg(windows)]
pub use render_fps::finish as finish_render_fps;
#[cfg(windows)]
pub use inplace::{title_memory_freeing, title_memory_section, title_memory_section_gone, title_memory_view};
#[cfg(windows)]
pub use watch::{
    kernel_writing, title_memory_allocated, title_memory_freed, title_memory_reading, title_memory_remapped,
    title_memory_remapping, title_memory_splitting, title_memory_unmapping, title_memory_written,
    writing as kernel_will_write,
};
