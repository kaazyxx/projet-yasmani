//! A title write has only the refreshes it meets made again (`YASMANI_TITLE_SPANS=1`, off by
//! default; read once a submission).
//!
//! Ported from kilo-nvidia (Kiloutre, GPL-3.0) `VICTORY_TITLE_SPANS`, commits 7899a12b / 36f6eaf5
//! (counter b2f310e2). There, a step that writes title memory had every refresh made in front of a
//! submission forgotten, and what was refreshed behind it went over its copies once more: some 25
//! flushes a frame; with the switch 47.25 -> 44.76 ms a frame, ABBA 6/6 (RTX 5070 Ti).
//!
//! Here `YASMANI_SCOPED_WRITES` (on) already forgets only the copies refreshed in front whose range
//! a write meets ([`super::Batch::invalidate_written`]); such a copy was then refreshed again whole,
//! over its front range. With this switch it stays noted as refreshed in front, and the next refresh
//! asked of it behind the write takes only the hull of what was written of that range
//! ([`super::Batch::add`]), or nothing. What was written is noted where the write is made
//! ([`super::Batch::title_wrote_as`]), with the blocks of the title's other views of those pages.
//! All is forgotten as before where that cannot be said (a page of very many views,
//! `YASMANI_VIEW_GUARD=0`), behind a step of ours that may write anywhere, and for a submission
//! not refreshed in front.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[cfg(windows)]
pub(super) fn on() -> bool {
    crate::asked_for!("YASMANI_TITLE_SPANS")
}

/// The hull of `[from, to)`'s intersections with `written`, if it meets any.
pub(super) fn hull(from: usize, to: usize, written: &[(usize, usize)]) -> Option<(usize, usize)> {
    written
        .iter()
        .map(|w| (w.0.max(from), w.1.min(to)))
        .filter(|w| w.0 < w.1)
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// Notes `[at, at + len)`, written by this submission's steps, into `written`, with `others`, the
/// 64 KiB blocks at which the title shows the same pages too.
pub(super) fn note(written: &mut Vec<(usize, usize)>, at: usize, len: usize, others: &[usize]) {
    if len == 0 {
        return;
    }
    written.push((at, at.saturating_add(len)));
    written.extend(others.iter().map(|&other| (other, other.saturating_add(crate::watch::PAGE))));
}

/// Since the last frame line: title writes the switch looked at, copies refreshed in front that
/// they met and that stayed noted, refreshes behind a write left out (off what it wrote), and
/// refreshes narrowed to the hull of what it wrote.
pub(super) static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
pub(super) const WRITES: usize = 0;
pub(super) const KEPT: usize = 1;
pub(super) const LEFT_OUT: usize = 2;
pub(super) const NARROWED: usize = 3;

#[inline]
pub(super) fn count(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The frame line (none while no write was looked at).
#[cfg(windows)]
pub(super) fn line(frames: f64) {
    let n: [f64; 4] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed) as f64 / frames);
    if n[WRITES] <= 0.0 {
        return;
    }
    tracing::info!(
        "title writes per frame (YASMANI_TITLE_SPANS is on): {:.1}; {:.1} copies refreshed in front met by one stayed noted, \
         behind them {:.1} refreshes left out and {:.1} narrowed to what was written",
        n[WRITES],
        n[KEPT],
        n[LEFT_OUT],
        n[NARROWED],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hull_is_of_what_is_met() {
        assert_eq!(hull(100, 200, &[]), None);
        assert_eq!(hull(100, 200, &[(0, 100), (200, 300)]), None, "edges that only touch");
        assert_eq!(hull(100, 200, &[(0, 101)]), Some((100, 101)));
        assert_eq!(hull(100, 200, &[(199, 300)]), Some((199, 200)));
        assert_eq!(hull(100, 200, &[(190, 195), (0, 50), (110, 120)]), Some((110, 195)));
        assert_eq!(hull(100, 200, &[(0, 1000)]), Some((100, 200)));
        assert_eq!(hull(100, 200, &[(150, 150)]), None, "nothing written");
    }

    #[test]
    fn a_write_is_noted_with_its_other_views() {
        let mut written = Vec::new();
        note(&mut written, 10, 0, &[0x1_0000]);
        assert!(written.is_empty(), "nothing written, nothing noted");
        note(&mut written, 10, 5, &[0x2_0000]);
        assert_eq!(written, [(10, 15), (0x2_0000, 0x2_0000 + crate::watch::PAGE)]);
    }
}
