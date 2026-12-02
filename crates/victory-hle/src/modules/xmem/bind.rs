//! Coalesced lazy page-table binding for Unified Memory (`um::lazy::bind` /
//! `um::lazy::unbind`), used by `xmem` whenever `victory_gpu::um::enabled()`.

use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Open,
    Replace,
    Close,
    Empty,
}

fn mode(physical: &Physical, op: &UmOp) -> Mode {
    match (physical.um_views.contains_key(&op.at), op.slice.is_some()) {
        (true, true) => Mode::Replace,
        (true, false) => Mode::Close,
        (false, true) => Mode::Open,
        (false, false) => Mode::Empty,
    }
}

fn compatible(first: &UmOp, next: &UmOp, n: usize) -> bool {
    first.at.checked_add(n * PAGE) == Some(next.at)
        && match (&first.slice, &next.slice) {
            (Some(a), Some(b)) => {
                Arc::ptr_eq(&a.section, &b.section) && a.index.checked_add(n) == Some(b.index)
            }
            (None, None) => true,
            _ => false,
        }
}

fn run(physical: &mut Physical, ops: &[UmOp], mode: Mode) -> bool {
    if mode == Mode::Empty {
        return true;
    }
    let base = ops[0].at;
    let len = ops.len() * PAGE;
    if mode != Mode::Open {
        victory_gpu::title_memory_unmapping(base, len);
    }
    let Some(first) = &ops[0].slice else {
        let Some(gone) = victory_gpu::um::lazy::unbind(base, len) else {
            return false;
        };
        let mut shown = shown_mut();
        for op in ops {
            if let Some(prev) = physical.um_views.remove(&op.at) {
                shown.forget(op.at, PAGE, &prev);
            }
        }
        return gone;
    };
    let Some(pool_id) = first.section.um else {
        return false;
    };
    first.section.settle(base);
    match victory_gpu::um::lazy::bind(pool_id, (first.index * PAGE) as u64, len, base) {
        Some(true) => {}
        _ => return false,
    }
    {
        let mut shown = shown_mut();
        for op in ops {
            let s = op.slice.as_ref().unwrap();
            if let Some(prev) = physical.um_views.insert(op.at, s.clone()) {
                shown.forget(op.at, PAGE, &prev);
            }
            shown.note(op.at, PAGE, s);
        }
    }
    victory_gpu::title_memory_remapped(base, len);
    for op in ops {
        let s = op.slice.as_ref().unwrap();
        victory_gpu::title_memory_view(
            op.at,
            PAGE,
            s.section.handle as usize,
            (s.index * PAGE) as u64,
        );
    }
    static CALLS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    let pages = CALLS[0].fetch_add(ops.len() as u64, Ordering::Relaxed) + ops.len() as u64;
    if mode == Mode::Replace {
        CALLS[2].fetch_add(ops.len() as u64, Ordering::Relaxed);
    }
    let runs = CALLS[1].fetch_add(1, Ordering::Relaxed) + 1;
    if runs.is_power_of_two() {
        tracing::info!(
            pages,
            runs,
            replacements = CALLS[2].load(Ordering::Relaxed),
            "lazy page binding runs"
        );
    }
    true
}

pub(super) fn apply(physical: &mut Physical, ops: Vec<UmOp>) -> bool {
    let mut ops = ops.into_iter().peekable();
    let mut ok = true;
    while let Some(first) = ops.next() {
        let kind = mode(physical, &first);
        let mut group = vec![first];
        while ops
            .peek()
            .is_some_and(|p| mode(physical, p) == kind && compatible(&group[0], p, group.len()))
        {
            group.push(ops.next().unwrap());
        }
        if !run(physical, &group, kind) {
            tracing::warn!(
                at = format_args!("{:#x}", group[0].at),
                pages = group.len(),
                "the driver did not map pages in the table"
            );
            ok = false;
        }
    }
    ok
}
