//! Fewer and shorter holds of the guards' lock (`VICTORY_GUARDS_LEAN=1`, [`on`]),
//! ported from `Whiplash-NVIDIA/crates/victory-gpu/src/watch/lean.rs` and adapted
//! to work seamlessly with both `VICTORY_PORT_GUARD=1` (shared `RwLock` + claims)
//! and `VICTORY_PORT_GUARD=0` (exclusive `RwLock` write lock).
//!
//! Four levers, each preserving every guard soundness invariant:
//! - [`one_hold`]: when `guard()` has no unsure holes to query Windows about,
//!   keep the acquired `GUARDS` lock straight into the walk instead of dropping
//!   and re-acquiring it.
//! - [`look`]: before blocking on exclusive `GUARDS.write()` during a write
//!   fault, check for a bounded window (`LOOK`) whether another thread already
//!   opened the block or released the lock (zero `VirtualQuery` when
//!   `VICTORY_FAULT_ASK=0`).
//! - [`open_one`]: zero-allocation single-block open for non-aliased faults
//!   (skips both `Vec`s in `open_given` and the copy `Vec` in `unguard`).
//! - [`prune`]: single `Instant::now()` across `Guards::opened` pruning.

#[cfg(feature = "diagnostics")]
use std::sync::atomic::AtomicU64;
#[cfg(feature = "diagnostics")]
use std::sync::atomic::Ordering::Relaxed;

/// Whether the lean guard-lock levers are on (`VICTORY_GUARDS_LEAN`; default on
/// under Wine, `=0` disables and restores prior lock behavior).
pub(super) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = ON_IN_TEST.get() {
        return on;
    }
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_GUARDS_LEAN") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::toggled_wine_default("VICTORY_GUARDS_LEAN"))
}

#[cfg(test)]
thread_local! {
    /// Override [`on`] for the current test thread (`None`: default/env).
    pub(super) static ON_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Override [`LOOK`] for the current test thread.
    pub(super) static LOOK_IN_TEST: std::cell::Cell<Option<std::time::Duration>> = const { std::cell::Cell::new(None) };
    /// Count of zero-alloc single-block opens via [`open_one`] on this test thread.
    pub(super) static ONE_BLOCK_IN_TEST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// Count of [`one_hold`] single-hold guards on this test thread.
    pub(super) static ONE_HOLD_IN_TEST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Lever (a): when `guard()` has no unsure holes to query Windows about, keep
/// the current `GUARDS` lock straight into the walk instead of dropping and
/// re-acquiring it.
#[inline]
pub(super) fn one_hold(lean: bool, unsure: &[usize]) -> bool {
    let kept = lean && unsure.is_empty();
    #[cfg(test)]
    if kept {
        ONE_HOLD_IN_TEST.set(ONE_HOLD_IN_TEST.get() + 1);
    }
    #[cfg(feature = "diagnostics")]
    if unsure.is_empty() {
        add(N::NothingToAsk, 1);
        if kept {
            add(N::OneHold, 1);
        }
    }
    kept
}

/// Outcome of [`look`].
pub(super) enum Look {
    /// Another thread opened the block: retry the store without taking the lock.
    Open,
    /// The exclusive lock became free and is now held.
    Taken(std::sync::RwLockWriteGuard<'static, super::Guards>),
    /// Bound expired without deciding: fall back to blocking `guards()`.
    Undecided,
}

/// Maximum time [`look`] waits before falling back to a blocking lock take.
pub(super) const LOOK: std::time::Duration = std::time::Duration::from_micros(50);

fn bound() -> std::time::Duration {
    #[cfg(test)]
    if let Some(most) = LOOK_IN_TEST.get() {
        return most;
    }
    LOOK
}

/// Lever (b): bounded lockless look before blocking on exclusive `GUARDS.write()`
/// in the non-`port_guard` fault path. Friendly to 6-core non-SMT CPUs (yields
/// after a few short spin iterations instead of burning a core).
pub(super) fn look(block: usize, at: usize, ours: bool) -> Look {
    if let Some(g) = super::guards_free() {
        return Look::Taken(g);
    }
    #[cfg(feature = "diagnostics")]
    add(N::Looks, 1);
    let (began, most) = (std::time::Instant::now(), bound());
    let mut tries = 0u32;
    loop {
        if !super::PROTECTED.any(block, block + 1) {
            let open = (!ours && !super::fault_asks() && super::again(at, 1)) || super::writable(at);
            #[cfg(feature = "diagnostics")]
            add(if open { N::LookOpen } else { N::LookUndecided }, 1);
            return if open { Look::Open } else { Look::Undecided };
        }
        if let Some(g) = super::guards_free() {
            #[cfg(feature = "diagnostics")]
            add(N::LookFree, 1);
            return Look::Taken(g);
        }
        if began.elapsed() >= most {
            #[cfg(feature = "diagnostics")]
            add(N::LookUndecided, 1);
            return Look::Undecided;
        }
        tries += 1;
        if tries <= 8 {
            for _ in 0..16 {
                std::hint::spin_loop();
            }
        } else {
            std::thread::yield_now();
        }
    }
}

/// Lever (c): single-block zero-allocation open for a non-aliased write fault.
/// If the block is aliased across multiple views, delegates to [`super::open`].
pub(super) fn open_one(g: &super::Guards, at: usize) -> usize {
    let block = at / super::BLOCK;
    if g.aliased.contains(block) {
        return super::open(g, at, at + 1);
    }
    let here = g.protected.contains(block);
    #[cfg(test)]
    ONE_BLOCK_IN_TEST.set(ONE_BLOCK_IN_TEST.get() + 1);
    if here {
        super::unguard_one(g, block);
    }
    #[cfg(feature = "diagnostics")]
    add(N::OneBlock, 1);
    usize::from(here)
}

/// Lever (d): prunes `opened` using a single `Instant::now()` timestamp.
pub(super) fn prune(
    opened: &mut std::collections::HashMap<usize, super::Opened, std::hash::BuildHasherDefault<super::PageHash>>,
    now: std::time::Instant,
    keep: std::time::Duration,
) {
    opened.retain(|_, o| now.saturating_duration_since(o.at) < keep);
}

#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
#[repr(usize)]
pub(super) enum N {
    NothingToAsk,
    OneHold,
    Looks,
    LookOpen,
    LookFree,
    LookUndecided,
    OneBlock,
    Fields,
}

#[cfg(feature = "diagnostics")]
static COUNTS: [AtomicU64; N::Fields as usize] = [const { AtomicU64::new(0) }; N::Fields as usize];

#[cfg(feature = "diagnostics")]
pub(super) fn add(what: N, n: u64) {
    if on() {
        COUNTS[what as usize].fetch_add(n, Relaxed);
    }
}
