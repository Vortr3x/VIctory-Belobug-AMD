//! Longest-first, block-claimed front refresh pass (`VICTORY_FRONT_FAST`).
//!
//! When enabled (on by default; `VICTORY_FRONT_FAST=0` restores the original
//! one-item-at-a-time pass), `Batch::refresh_spans` schedules independent front
//! refresh items across the wide helper pool in two tiers:
//! 1. **Long items first** (descending size, claimed 1 at a time): buffer copies
//!    of at least [`LONG`] bytes (1 MiB) and textures likely to read title memory
//!    (`Staging::likely_read`), eliminating straggler tails on 6-core CPUs.
//! 2. **Remaining short items in blocks** (up to [`BLOCK`] items per atomic
//!    claim, scaled down on small passes so every thread stays busy), batching
//!    shared `PREPARING` and `FLUSHES` counter increments once per block.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::{Batch, PREPARING};
#[cfg(feature = "diagnostics")]
use super::FLUSHES;

/// A copy refreshed in the front pass: `(shadow, from, to)`.
pub(super) type Span = (Arc<crate::shadow::Shadow>, usize, usize);

/// Copy span threshold (1 MiB) above which an item is scheduled as a long item.
const LONG: usize = 1 << 20;

/// Maximum short items claimed per atomic fetch.
pub(super) const BLOCK: usize = 64;

/// Whether the longest-first block-claimed front pass is enabled
/// (`VICTORY_FRONT_FAST=0` disables and restores the one-item-at-a-time loop).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_FRONT_FAST").is_none_or(|v| v != "0"))
}

/// Runs the front pass's items across the wide helper pool and calling thread.
pub(super) fn at_once(
    fast: bool,
    spans: Vec<Span>,
    due: Vec<Arc<crate::texture::Staging>>,
    many: bool,
) {
    let items = spans.len() + due.len();
    if items == 0 {
        return;
    }
    if !fast {
        crate::shadow::wide_each(items, move |i| {
            let Some(i) = i.checked_sub(due.len()) else {
                due[i].refresh();
                return;
            };
            let (shadow, from, to) = &spans[i];
            if many && shadow.nothing_new(*from, *to - *from) {
                #[cfg(feature = "diagnostics")]
                FLUSHES[2].fetch_add(1, Ordering::Relaxed);
                return;
            }
            Batch::update(shadow, *from, *to);
        });
        return;
    }
    let weights = due
        .iter()
        .map(|t| if t.likely_read() { t.read_len().max(1) as u64 } else { 0 })
        .chain(spans.iter().map(|(_, from, to)| span_weight(*from, *to)));
    let plan = Plan::new(weights, crate::shadow::helpers() + 1);
    let textures = due.len();
    run(plan, move |i, tally| {
        let Some(i) = i.checked_sub(textures) else {
            let (us, read) = due[i].refresh_quiet();
            tally.preparing[2] += us;
            tally.preparing[3] += read as u64;
            return;
        };
        let (shadow, from, to) = &spans[i];
        if many && shadow.nothing_new(*from, *to - *from) {
            tally.dropped += 1;
            return;
        }
        let (us, copied) = update_quiet(shadow, *from, *to);
        tally.preparing[0] += us;
        tally.preparing[1] += copied as u64;
    });
}

fn span_weight(from: usize, to: usize) -> u64 {
    let len = to.saturating_sub(from);
    if len >= LONG { len as u64 } else { 0 }
}

fn update_quiet(shadow: &crate::shadow::Shadow, from: usize, to: usize) -> (u64, usize) {
    let started = std::time::Instant::now();
    let _one = crate::timeline::span("a copy's refresh");
    let copied = shadow.update(from, to - from);
    let us = started.elapsed().as_micros() as u64;
    #[cfg(feature = "diagnostics")]
    crate::copystat::range(from, to - from, us, 0);
    (us, copied)
}

#[derive(Default)]
struct Tally {
    dropped: u64,
    preparing: [u64; 4],
}

impl Tally {
    fn add(&self) {
        #[cfg(feature = "diagnostics")]
        if self.dropped > 0 {
            FLUSHES[2].fetch_add(self.dropped, Ordering::Relaxed);
        }
        for (slot, &n) in PREPARING.iter().zip(&self.preparing) {
            if n > 0 {
                slot.fetch_add(n, Ordering::Relaxed);
            }
        }
    }
}

/// Claim schedule: long items first (descending weight, 1 per claim), then the
/// remaining items in blocks of at most `block`.
#[derive(Debug)]
struct Plan {
    order: Vec<usize>,
    long: usize,
    block: usize,
}

impl Plan {
    fn new(weights: impl Iterator<Item = u64>, threads: usize) -> Plan {
        let (mut long, mut rest) = (Vec::new(), Vec::new());
        for (i, w) in weights.enumerate() {
            if w > 0 {
                long.push((w, i));
            } else {
                rest.push(i);
            }
        }
        long.sort_by_key(|a| std::cmp::Reverse(a.0));
        let block = block_for(rest.len(), threads);
        let n = long.len();
        let mut order: Vec<usize> = long.into_iter().map(|(_, i)| i).collect();
        order.extend(rest);
        Plan { order, long: n, block: block.max(1) }
    }

    fn claims(&self) -> usize {
        self.long + (self.order.len() - self.long).div_ceil(self.block)
    }

    fn claim(&self, c: usize) -> &[usize] {
        if c < self.long {
            return &self.order[c..c + 1];
        }
        let from = self.long + (c - self.long) * self.block;
        &self.order[from..(from + self.block).min(self.order.len())]
    }
}

fn block_for(rest: usize, threads: usize) -> usize {
    (rest / (threads.max(1) * 8)).clamp(1, BLOCK)
}

fn run(plan: Plan, work: impl Fn(usize, &mut Tally) + Send + Sync + 'static) {
    let plan = Arc::new(plan);
    let claims = plan.claims();
    crate::shadow::wide_each(claims, move |c| {
        let mut tally = Tally::default();
        for &i in plan.claim(c) {
            work(i, &mut tally);
        }
        tally.add();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_items_are_claimed_first_descending_then_rest_in_blocks() {
        let weights = [0u64, 4 << 20, 0, 16 << 20, 0, 2 << 20, 0, 0];
        let plan = Plan::new(weights.into_iter(), 1);
        assert_eq!(plan.long, 3);
        assert_eq!(plan.claim(0), &[3]);
        assert_eq!(plan.claim(1), &[1]);
        assert_eq!(plan.claim(2), &[5]);
        let mut rest = Vec::new();
        for c in 3..plan.claims() {
            rest.extend_from_slice(plan.claim(c));
        }
        assert_eq!(rest, vec![0, 2, 4, 6, 7]);
    }

    #[test]
    fn block_sizing_scales_with_threads_and_caps_at_block() {
        assert_eq!(block_for(10, 6), 1);
        assert_eq!(block_for(480, 6), 10);
        assert_eq!(block_for(100_000, 6), BLOCK);
    }
}
