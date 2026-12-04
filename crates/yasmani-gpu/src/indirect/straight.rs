//! Indirect executions that read the title's own argument records where they
//! lie, with no clamp pass of ours (`YASMANI_CLAMP_GONE=1`, off by default;
//! ported from lennix1337/butucas-build's `VICTORY_CLAMP_GONE`, `_CARRY`,
//! `_RANGE`, GPL-3.0).
//!
//! Where the bytes are: the title's argument records are in a host copy in
//! the card's memory (`Shadow::carded`), written there by the title's own
//! compute passes or sent up from the CPU's side by the list's refreshes
//! (made before the list runs). Each execution of one record had them copied
//! and bounded by a pass of ours into a scratch buffer (`super::bound`, the
//! batches of `super::batch`), and read them from there.
//!
//! With the switch, the wait the clamp's pass stood behind is taken from the
//! title. Before it reads a buffer as indirect arguments the title writes an
//! enhanced buffer barrier on it whose access after is `INDIRECT_ARGUMENT`.
//! Such a barrier (`crate::list::indirect_names`) is recorded, beside the wait
//! the call made before, as a buffer barrier on the host copy that publishes
//! earlier writes to the command processor (a global unordered-access
//! barrier does not: butucas's first version hung there), and the list notes
//! the copy as made visible to indirect reads (`crate::draw::State`). An
//! execution of one record without a count buffer that reads a copy so noted
//! reads it where it lies. Any other (the copy not named in this list, a
//! count buffer, more than one record, a copy that is not in the card's
//! memory) is clamped as before. A note ends at a copy into the buffer, at a
//! barrier of the title's on it that names no indirect read, and at the
//! list's reset.
//!
//! What the clamp guards besides: a record that is not the title's (a pass
//! we dropped or translated wrongly leaves whatever the memory held, and a
//! draw of four billion vertices runs until the display driver is reset). So
//! the clamp stays while a host pipeline is queued and not made
//! (`crate::pipeline::making`) and for [`quiet_for`] milliseconds after (20 s,
//! `YASMANI_CLAMP_SKIP_QUIET_MS`): the loading and the first seconds of a
//! world, where dispatches of programs not made yet are dropped.
//!
//! `YASMANI_CLAMP_CARRY=1` (needs `_GONE`): a copy the title named for
//! indirect reads in another list or an earlier frame is read where it lies
//! too. It rests on the title naming a copy for every shader write of it if
//! it ever names it, which is not proved; and on the finish and flush of all
//! work between two `ExecuteCommandLists` (lists joined into one submission
//! of ours are not separated by one).
//!
//! `YASMANI_CLAMP_RANGE=1` (needs `_GONE`): a naming barrier on a title
//! buffer no single host copy covers (another copy overlaps it) is made one
//! global barrier that publishes to the front end, and notes the title
//! buffer's address range; an execution whose record lies in a noted range
//! reads it where it lies.
//!
//! Trust: a shader write to the arguments after the title's barrier and
//! before the read, with no barrier of the title's between, would be a race
//! on the console too.
//!
//! Counters: the frame line [`line`] ("indirect executions that read the
//! title's records without a clamp").

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

fn set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v == "1")
}

/// Whether `YASMANI_CLAMP_GONE=1` was asked for (read once).
fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| set("YASMANI_CLAMP_GONE"))
}

/// Whether executions read the title's records where its barriers named them
/// (`YASMANI_CLAMP_GONE=1`), on a device with enhanced barriers (without them
/// a buffer barrier does not make a write visible to the command processor's
/// read of arguments). Off until the host is up.
pub(crate) fn gone() -> bool {
    if !asked() {
        return false;
    }
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    if let Some(&yes) = SUPPORTED.get() {
        return yes;
    }
    let Some(host) = crate::host::host() else { return false };
    *SUPPORTED.get_or_init(|| {
        let yes = crate::host::place::enhanced_barriers(host);
        if yes {
            tracing::info!(
                "YASMANI_CLAMP_GONE: indirect records the title's barriers name are read where they lie (CARRY {}, RANGE {})",
                carry(),
                range_on()
            );
        } else {
            tracing::warn!("YASMANI_CLAMP_GONE: the device has no enhanced barriers; every indirect record stays clamped");
        }
        yes
    })
}

/// `YASMANI_CLAMP_CARRY=1` (read once; needs [`gone`]).
pub(crate) fn carry() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    asked() && *ON.get_or_init(|| set("YASMANI_CLAMP_CARRY"))
}

/// `YASMANI_CLAMP_RANGE=1` (read once; needs [`gone`]).
pub(crate) fn range_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    asked() && *ON.get_or_init(|| set("YASMANI_CLAMP_RANGE"))
}

/// The line the start prints when the switches are asked for (`None`: off).
pub(crate) fn start_line() -> Option<String> {
    let gone = std::env::var_os("YASMANI_CLAMP_GONE").is_some_and(|v| v == "1");
    if !gone {
        let stray = ["YASMANI_CLAMP_CARRY", "YASMANI_CLAMP_RANGE"].into_iter().filter(|n| set(n)).collect::<Vec<_>>();
        return (!stray.is_empty()).then(|| format!("{} set without YASMANI_CLAMP_GONE=1: no effect", stray.join(", ")));
    }
    let mut also = Vec::new();
    if set("YASMANI_CLAMP_CARRY") {
        also.push("CARRY");
    }
    if set("YASMANI_CLAMP_RANGE") {
        also.push("RANGE");
    }
    Some(format!(
        "argument clamps left out where the title's barriers name the records (YASMANI_CLAMP_GONE{}{}; needs enhanced barriers; counts in the log line \"indirect executions that read the title's records\")",
        if also.is_empty() { "" } else { " + " },
        also.join(" + ")
    ))
}

/// The access bit of an indirect argument read (`D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT`).
pub(crate) const INDIRECT_ARGUMENT: u32 = 0x200;

/// Milliseconds with no host pipeline being made after which a clamp may be
/// left out (`YASMANI_CLAMP_SKIP_QUIET_MS`, 20,000).
fn quiet_for() -> u64 {
    static MS: OnceLock<u64> = OnceLock::new();
    *MS.get_or_init(|| std::env::var("YASMANI_CLAMP_SKIP_QUIET_MS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(20_000))
}

/// Executions read where they lie (0); kept clamped for their layout, a count
/// buffer, more than one record or a copy not in the card's memory (1); while
/// or soon after a pipeline was being made (2); for a copy no barrier of the
/// title's named in this list (3); title barrier calls that named a copy (4);
/// of the unnamed: no barrier ever named the copy (5), named in another list
/// (6), named here and ended by a copy into it or a barrier (7); naming
/// barriers not made buffer barriers for want of bytes (8), for an overlapping
/// copy (9), for no host copy (10); of the straight, carried from another
/// list (11); global front-end barriers of ours (12); of the straight, on a
/// noted range (13); of the clamped, after a global group of the title's that
/// names indirect reads in the same list (14).
static COUNTS: [AtomicU64; 15] = [const { AtomicU64::new(0) }; 15];

/// Why an execution was clamped for want of a naming barrier ([`COUNTS`] 5 to 7).
pub(crate) const NEVER: usize = 0;
pub(crate) const OTHER_LIST: usize = 1;
pub(crate) const CLEARED: usize = 2;

pub(crate) fn carried() {
    COUNTS[11].fetch_add(1, Relaxed);
}
pub(crate) fn global_extra() {
    COUNTS[12].fetch_add(1, Relaxed);
}
pub(crate) fn ranged() {
    COUNTS[13].fetch_add(1, Relaxed);
}
pub(crate) fn after_global() {
    COUNTS[14].fetch_add(1, Relaxed);
}
/// A naming barrier was not made a buffer barrier: no bytes known (0), an
/// overlapping copy (1), no host copy (2).
pub(crate) fn unresolved(why: usize) {
    COUNTS[8 + why.min(2)].fetch_add(1, Relaxed);
}
/// A title barrier call named at least one copy for indirect reads.
pub(crate) fn named_group() {
    COUNTS[4].fetch_add(1, Relaxed);
}

/// The copies a barrier of the title's ever named for indirect reads (4,096
/// at most): a reason in the line, and what [`carry`] reads.
static EVER: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

/// Notes the copy `id` as ever named (`remember`), or says whether it was.
pub(crate) fn ever_named(id: u64, remember: bool) -> bool {
    let mut ever = EVER.lock().unwrap_or_else(|e| e.into_inner());
    if remember {
        if !ever.contains(&id) && ever.len() < 4096 {
            ever.push(id);
        }
        return true;
    }
    ever.contains(&id)
}

/// The title address ranges a barrier ever named for indirect reads (1,024 at most).
static EVER_RANGES: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(Vec::new());

/// Notes `[from, to)` as ever named (`remember`), or says whether it lies in one that was.
pub(crate) fn ever_range(from: u64, to: u64, remember: bool) -> bool {
    let mut ever = EVER_RANGES.lock().unwrap_or_else(|e| e.into_inner());
    if remember {
        if !ever.iter().any(|&(f, t)| f <= from && to <= t) && ever.len() < 1024 {
            ever.push((from, to));
        }
        return true;
    }
    ever.iter().any(|&(f, t)| f <= from && to <= t)
}

/// When a host pipeline was last being made (ms from the start).
static CHANGED: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// Whether no host pipeline was queued and not yet made for [`quiet_for`]
/// milliseconds (looked at once in 64 executions of a thread).
fn quiet() -> bool {
    thread_local! {
        static LOOK: std::cell::Cell<(u32, bool)> = const { std::cell::Cell::new((0, false)) };
    }
    LOOK.with(|look| {
        let (n, was) = look.get();
        let now = if n.is_multiple_of(64) {
            let now = now_ms();
            if crate::pipeline::making() > 0 {
                CHANGED.store(now, Relaxed);
            }
            now.saturating_sub(CHANGED.load(Relaxed)) >= quiet_for()
        } else {
            was
        };
        look.set((n.wrapping_add(1), now));
        now
    })
}

/// Whether the execution of `max` records of `kind` at byte `offset` of a
/// host copy, `stride` apart, may read them where they lie: one record, no
/// count buffer, a copy in the card's memory, a layout the clamp would take,
/// a copy the title's barrier named (`unnamed` is `None`), and no pipeline
/// being made lately.
pub(crate) fn take((kind, stride, max): (u32, u32, u32), offset: u64, counted: bool, carded: bool, unnamed: Option<usize>) -> bool {
    if counted || max != 1 || !carded || super::validate_layout((kind, stride, 1), offset, None).is_none() {
        COUNTS[1].fetch_add(1, Relaxed);
        return false;
    }
    if let Some(why) = unnamed {
        COUNTS[3].fetch_add(1, Relaxed);
        COUNTS[5 + why.min(2)].fetch_add(1, Relaxed);
        return false;
    }
    if !quiet() {
        COUNTS[2].fetch_add(1, Relaxed);
        return false;
    }
    COUNTS[0].fetch_add(1, Relaxed);
    true
}

/// The frame line, per frame (nothing while the switch is off and nothing was counted).
pub(crate) fn line(frames: f64) {
    let [straight, layout, recent, unnamed, groups, never, other, cleared, no_bytes, overlap, no_copy, carried, global, ranged, after_global] =
        std::array::from_fn::<f64, 15, _>(|i| COUNTS[i].swap(0, Relaxed) as f64 / frames.max(1.0));
    if !gone() && straight + layout + recent + unnamed + groups == 0.0 {
        return;
    }
    tracing::info!(
        "indirect executions that read the title's records without a clamp (YASMANI_CLAMP_GONE: now {}, CARRY {}, RANGE {}), per frame: \
         {straight:.0}; clamped as before for their layout, count or copy {layout:.0}, while or within {} s of a pipeline being made {recent:.0}, \
         for a copy the title's barriers did not name for indirect reads {unnamed:.0}; title barrier calls made buffer barriers that name \
         indirect reads {groups:.0}; of the unnamed: no barrier ever named the copy {never:.0}, named in another list {other:.0}, named here \
         and ended since {cleared:.0}; naming barriers left as they were for want of bytes {no_bytes:.0}, for an overlapping copy {overlap:.0}, \
         for no host copy {no_copy:.0}; of the straight, on a copy named in another list or frame {carried:.0}, on a record in a named address \
         range {ranged:.0}; global front-end barriers of ours {global:.0}; of the clamped, after a global title barrier that names indirect \
         reads in the same list {after_global:.0}",
        if gone() { "on" } else { "off" },
        if carry() { "on" } else { "off" },
        if range_on() { "on" } else { "off" },
        quiet_for() / 1000,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record is left to the clamp for its layout, a count buffer, more
    /// than one record, a copy not in the card's memory, or a copy no barrier
    /// named, before the pipeline guard is looked at.
    #[test]
    fn records_stay_clamped_unless_named_and_plain() {
        const DRAW: u32 = 0;
        assert!(!take((DRAW, 16, 1), 0, true, true, None));
        assert!(!take((DRAW, 16, 2), 0, false, true, None));
        assert!(!take((DRAW, 16, 1), 0, false, false, None));
        assert!(!take((DRAW, 12, 1), 0, false, true, None));
        assert!(!take((DRAW, 16, 1), 2, false, true, None));
        assert!(!take((DRAW, 16, 1), 0, false, true, Some(NEVER)));
    }

    /// A range is found in one noted earlier that holds it whole.
    #[test]
    fn ranges_ever_named_hold_what_lies_inside() {
        let base = 0x7fff_0000_0000u64;
        ever_range(base, base + 0x1000, true);
        assert!(ever_range(base + 0x10, base + 0x20, false));
        assert!(!ever_range(base + 0xff0, base + 0x1010, false));
        assert!(!ever_range(base - 0x10, base + 0x10, false));
    }
}
