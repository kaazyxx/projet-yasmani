//! What the title says of its GPU resource memory (`YASMANI_RECOMP_READBACK=1|2`,
//! or `YASMANI_RECOMP=1|2`; off by default), and the copy-backs, refreshes and
//! texture readbacks that this lets go.
//!
//! From ReVIctory by ReTerryDavis (GPL-3.0, `crates/victory-gpu/src/recomp_mem.rs`).
//! `yasmani-recomp`'s `mem` group replaces the title's two functions through
//! which every Heap 0 (cached) and Heap 2 (write-combined) resource allocation
//! goes (`+0x2474690` and `+0x1086b0`), and tells [`on_alloc`] and [`on_free`]
//! each allocation's `(address, length, cpu_access, heap_bits)`:
//!
//! - `cpu_access == 0`: only the GPU uses it (an optional first fill by the
//!   CPU, then never written or read by it).
//! - `1`: the CPU writes it, never reads it.
//! - `2`: the CPU reads it (readback rings and accessors).
//! - `3`: the CPU reads and writes it.
//!
//! With that:
//!
//! - **copy-back** (`Shadow::gpu_writes` / `shader_writes`): what shaders
//!   write in memory the CPU never reads stays on the card
//!   ([`filter_gpu_write`]): mode 1 for `cpu_access == 0` allocations that are
//!   page-isolated or hold the whole copy, mode 2 for every allocation with
//!   `cpu_access & 2 == 0`. A wide write over mixed allocations keeps the
//!   pieces that are not so.
//! - **refreshes** (`Shadow::update` and the looks and asks before it): of a
//!   `cpu_access == 0` allocation that a copy has taken whole since it was
//!   made ([`mark_synced`]), that copy brings nothing up again, asks nothing of
//!   the write watch ([`refresh_skippable`]). Unlike ReVIctory the "taken" is
//!   per copy (two copies of the same memory each take it once), and every
//!   write of ours to the memory, a remap or a free forgets it
//!   ([`invalidate_synced`]). Mode 1 only for page-isolated allocations or
//!   ones that hold the whole copy, mode 2 for all.
//! - **texture readback** (`texback::wanted`): not for a texture whose memory
//!   is an allocation with `cpu_access & 2 == 0` ([`skip_texture_readback`]).
//!
//! A copy takes an allocation only [`MIN_AGE`] frames after the title made
//! it: a window refreshed for another buffer beside it may otherwise take it
//! before the title has filled it (its first fill by the CPU).
//!
//! Memory that no call told of (allocated another way) keeps everything as
//! before. What is left out: if the title's CPU did write `cpu_access == 0`
//! memory after the copy took it, the copy would not see it; and another copy
//! of the same memory does not see what shaders left on the card through
//! this one (as with `YASMANI_WC_NO_BACK`).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::RwLock;
use std::sync::atomic::{
    AtomicBool, AtomicU8, AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

/// `0` off, `1` conservative, `2` aggressive (see the module).
static MODE: AtomicU8 = AtomicU8::new(0);
/// Whether any allocation was told of (until then every query says no at once).
static ANY: AtomicBool = AtomicBool::new(false);
/// Moves on with every change of the map: the thread caches start over.
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Of each 1 MiB of address space (modulo 256), how many live allocations in
/// it a copy has taken: a refresh's look out of all others costs one load.
const BUCKETS: usize = 256;
const BUCKET_SHIFT: u32 = 20;
static SYNCED_IN_BUCKET: [AtomicU32; BUCKETS] = [const { AtomicU32::new(0) }; BUCKETS];

#[inline(always)]
fn bucket_of(addr: u64) -> usize {
    ((addr >> BUCKET_SHIFT) as usize) & (BUCKETS - 1)
}

fn for_each_bucket(start: u64, end: u64, mut f: impl FnMut(usize)) {
    if start >= end {
        return;
    }
    let first = start >> BUCKET_SHIFT;
    let last = (end - 1) >> BUCKET_SHIFT;
    for k in 0..(last - first + 1).min(BUCKETS as u64) {
        f(((first + k) as usize) & (BUCKETS - 1));
    }
}

fn adjust_synced_buckets(start: u64, end: u64, add: bool) {
    for_each_bucket(start, end, |b| {
        if add {
            SYNCED_IN_BUCKET[b].fetch_add(1, Release);
        } else {
            SYNCED_IN_BUCKET[b].fetch_sub(1, Release);
        }
    });
}

/// Frames after its allocation before a copy may take an allocation (tests: 0).
static MIN_AGE: AtomicU64 = AtomicU64::new(3);

/// The most allocations one [`mark_synced`] looks at.
const SCAN: usize = 256;

/// How many copies' takings an allocation remembers.
const TAKERS: usize = 2;

/// One live title allocation in Heap 0 or Heap 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AllocEntry {
    start: u64,
    end: u64,
    cpu_access: u8,
    heap_bits: u8,
    /// The copies (`Shadow` ids, 0: none) that took the allocation whole
    /// since it was made or last written by us.
    synced: [u64; TAKERS],
    /// The frame it was made in (`crate::frame::current`).
    born: u64,
}

impl AllocEntry {
    fn page_isolated(self) -> bool {
        (self.start & 0xfff) == 0 && (self.end & 0xfff) == 0
    }

    fn any_synced(self) -> bool {
        self.synced.iter().any(|&id| id != 0)
    }

    /// Whether the allocation holds all of the copy `[buf_start, buf_start + buf_len)`.
    fn holds(self, buf_start: u64, buf_len: u64) -> bool {
        self.start <= buf_start && buf_start.checked_add(buf_len).is_some_and(|e| self.end >= e)
    }

    /// Whether what shaders write in it may stay on the card.
    fn no_readback(self, mode: u8, dedicated: bool, buf_start: u64, buf_len: u64) -> bool {
        if (self.cpu_access & 2) != 0 {
            return false;
        }
        match mode {
            1 => self.cpu_access == 0 && (self.page_isolated() || dedicated && self.holds(buf_start, buf_len)),
            2 => true,
            _ => false,
        }
    }

    /// Whether a copy that took it need not bring it up again.
    fn no_refresh(self, mode: u8, dedicated: bool, buf_start: u64, buf_len: u64) -> bool {
        self.cpu_access == 0
            && match mode {
                1 => self.page_isolated() || dedicated && self.holds(buf_start, buf_len),
                2 => true,
                _ => false,
            }
    }
}

static ALLOCS: RwLock<BTreeMap<u64, AllocEntry>> = RwLock::new(BTreeMap::new());

/// Live allocations and bytes by `cpu_access`.
static LIVE_COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static LIVE_BYTES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Counts since the last line ([`line`]).
mod p {
    /// Copy-backs left whole on the card (calls, bytes).
    pub const BACK_SKIPPED: usize = 0;
    pub const BACK_SKIPPED_BYTES: usize = 1;
    /// Copy-backs kept whole (calls); of them, for `cpu_access & 2` and for mode 1's rules.
    pub const BACK_KEPT: usize = 2;
    pub const BACK_KEPT_READ: usize = 3;
    pub const BACK_KEPT_RULE: usize = 4;
    /// Copy-backs cut to their pieces that are not left.
    pub const BACK_SPLIT: usize = 5;
    /// Refreshes (and their looks and asks) let go.
    pub const REFRESH_SKIPPED: usize = 6;
    /// Texture readbacks let go; kept for `cpu_access & 2`; kept, memory not told of.
    pub const TEX_SKIPPED: usize = 7;
    pub const TEX_KEPT: usize = 8;
    pub const TEX_UNKNOWN: usize = 9;
    /// Copies of `crate::picked` not declared.
    pub const PICKED_SKIPPED: usize = 10;
    /// Allocations a copy took whole (marked).
    pub const MARKED: usize = 11;
    /// Takings forgotten by a write of ours, a remap or a free.
    pub const FORGOTTEN: usize = 12;
    pub const N: usize = 13;
}
static PERIOD: [AtomicU64; p::N] = [const { AtomicU64::new(0) }; p::N];

/// Sets the mode (`0` off, `1` conservative, `2` aggressive).
pub fn set_mode(mode: u8) {
    MODE.store(mode.min(2), Release);
    GENERATION.fetch_add(1, Release);
    if mode > 0 {
        tracing::info!(
            mode,
            "surgical recomp [readback]: memory the title's CPU never reads keeps its shaders' writes on the card, and taken GPU-only memory is not refreshed (YASMANI_RECOMP_READBACK)"
        );
    }
}

/// The mode.
#[inline(always)]
pub fn mode() -> u8 {
    MODE.load(Relaxed)
}

// ---------------------------------------------------------------------------
// A per-thread cache of the last 8 allocations looked up (no lock on a hit).

#[derive(Clone, Copy)]
struct LocalCache {
    epoch: u64,
    next: usize,
    entries: [Option<AllocEntry>; 8],
}

thread_local! {
    static CACHE: Cell<LocalCache> = const { Cell::new(LocalCache { epoch: 0, next: 0, entries: [None; 8] }) };
}

fn cache_lookup(addr: u64, end: u64, epoch: u64) -> Option<AllocEntry> {
    CACHE
        .try_with(|cell| {
            let c = cell.get();
            if c.epoch != epoch {
                return None;
            }
            c.entries.into_iter().flatten().find(|e| e.start <= addr && end <= e.end)
        })
        .ok()
        .flatten()
}

fn cache_insert(entry: AllocEntry, epoch: u64) {
    let _ = CACHE.try_with(|cell| {
        let mut c = cell.get();
        if c.epoch != epoch {
            c = LocalCache { epoch, next: 0, entries: [None; 8] };
        }
        let slot = c.next & 7;
        c.entries[slot] = Some(entry);
        c.next = (slot + 1) & 7;
        cell.set(c);
    });
}

/// The allocation that holds all of `[addr, end)`, if one does.
fn covering(addr: u64, end: u64) -> Option<AllocEntry> {
    let epoch = GENERATION.load(Acquire);
    if let Some(entry) = cache_lookup(addr, end, epoch) {
        return Some(entry);
    }
    let found = {
        let map = ALLOCS.read().unwrap_or_else(|e| e.into_inner());
        map.range(..=addr).next_back().map(|(_, &e)| e).filter(|e| e.end >= end)
    };
    if let Some(e) = found {
        cache_insert(e, epoch);
    }
    found
}

fn removed(old: AllocEntry) {
    let idx = (old.cpu_access & 3) as usize;
    LIVE_COUNT[idx].fetch_sub(1, Relaxed);
    LIVE_BYTES[idx].fetch_sub(old.end - old.start, Relaxed);
    if old.any_synced() {
        adjust_synced_buckets(old.start, old.end, false);
    }
}

// ---------------------------------------------------------------------------
// What the title's allocator tells (`yasmani-recomp`'s `mem`).

/// The title allocated `[addr, addr + len)` with `cpu_access` (`0..=3`) and
/// `heap_bits`. Whatever the map held over it goes (an allocation given back
/// another way).
pub extern "system" fn on_alloc(addr: u64, len: u64, cpu_access: u8, heap_bits: u8) {
    if addr == 0 || len == 0 {
        return;
    }
    let Some(end) = addr.checked_add(len) else {
        return;
    };
    let access = cpu_access & 3;
    let mut map = ALLOCS.write().unwrap_or_else(|e| e.into_inner());
    let mut stale = Vec::new();
    if let Some((&k, v)) = map.range(..addr).next_back()
        && v.end > addr
    {
        stale.push(k);
    }
    stale.extend(map.range(addr..end).map(|(&k, _)| k));
    for k in stale {
        if let Some(old) = map.remove(&k) {
            removed(old);
        }
    }
    let born = crate::frame::current();
    map.insert(addr, AllocEntry { start: addr, end, cpu_access: access, heap_bits, synced: [0; TAKERS], born });
    LIVE_COUNT[access as usize].fetch_add(1, Relaxed);
    LIVE_BYTES[access as usize].fetch_add(len, Relaxed);
    GENERATION.fetch_add(1, Release);
    ANY.store(true, Release);
}

/// The title gave back the allocation at `addr`.
pub extern "system" fn on_free(addr: u64) {
    if addr == 0 || !ANY.load(Acquire) {
        return;
    }
    let mut map = ALLOCS.write().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = map.remove(&addr) {
        removed(old);
        GENERATION.fetch_add(1, Release);
    }
}

// ---------------------------------------------------------------------------
// Copy-back.

/// What becomes of shaders' writes of `[address, address + len)`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WriteFilter {
    /// All of it stays on the card.
    SkipAll,
    /// All of it comes back, as before.
    KeepWhole,
    /// These pieces `(start, end)` come back, the rest stays on the card.
    KeepSubranges(Vec<(u64, u64)>),
}

/// What becomes of shaders' writes of `[address, address + len)` of a copy of
/// `[buf_start, buf_start + buf_len)` (`dedicated`: a copy of one buffer, not
/// a window).
pub(crate) fn filter_gpu_write(address: u64, len: u64, dedicated: bool, buf_start: u64, buf_len: u64) -> WriteFilter {
    let m = MODE.load(Relaxed);
    if m == 0 || len == 0 || !ANY.load(Acquire) {
        return WriteFilter::KeepWhole;
    }
    let Some(end) = address.checked_add(len) else {
        return WriteFilter::KeepWhole;
    };
    if let Some(entry) = covering(address, end) {
        return if entry.no_readback(m, dedicated, buf_start, buf_len) {
            PERIOD[p::BACK_SKIPPED].fetch_add(1, Relaxed);
            PERIOD[p::BACK_SKIPPED_BYTES].fetch_add(len, Relaxed);
            WriteFilter::SkipAll
        } else {
            PERIOD[p::BACK_KEPT].fetch_add(1, Relaxed);
            PERIOD[if entry.cpu_access & 2 != 0 { p::BACK_KEPT_READ } else { p::BACK_KEPT_RULE }].fetch_add(1, Relaxed);
            WriteFilter::KeepWhole
        };
    }
    // Over several allocations: only the pieces that may stay are cut out;
    // memory no allocation holds comes back.
    let mut keep = Vec::new();
    let (mut cursor, mut skipped) = (address, 0u64);
    {
        let map = ALLOCS.read().unwrap_or_else(|e| e.into_inner());
        let first = map.range(..address).next_back().filter(|(_, v)| v.end > address).map_or(address, |(&k, _)| k);
        for (_, &entry) in map.range(first..end) {
            if entry.end <= cursor {
                continue;
            }
            if entry.no_readback(m, dedicated, buf_start, buf_len) {
                let (lo, hi) = (entry.start.max(cursor), entry.end.min(end));
                if lo > cursor {
                    keep.push((cursor, lo));
                }
                skipped += hi - lo;
                cursor = hi;
            }
        }
    }
    if skipped == 0 {
        PERIOD[p::BACK_KEPT].fetch_add(1, Relaxed);
        return WriteFilter::KeepWhole;
    }
    if cursor < end {
        keep.push((cursor, end));
    }
    PERIOD[p::BACK_SKIPPED_BYTES].fetch_add(skipped, Relaxed);
    if keep.is_empty() {
        PERIOD[p::BACK_SKIPPED].fetch_add(1, Relaxed);
        WriteFilter::SkipAll
    } else {
        PERIOD[p::BACK_SPLIT].fetch_add(1, Relaxed);
        WriteFilter::KeepSubranges(keep)
    }
}

// ---------------------------------------------------------------------------
// Refreshes.

/// Whether the copy `shadow` (of `[buf_start, buf_start + buf_len)`) need not
/// bring `[start, start + len)` up again: it lies in one `cpu_access == 0`
/// allocation that this copy took whole since it was made.
pub(crate) fn refresh_skippable(shadow: u64, start: u64, len: u64, dedicated: bool, buf_start: u64, buf_len: u64) -> bool {
    let m = MODE.load(Relaxed);
    if m == 0 || len == 0 || shadow == 0 || SYNCED_IN_BUCKET[bucket_of(start)].load(Relaxed) == 0 {
        return false;
    }
    let Some(end) = start.checked_add(len) else {
        return false;
    };
    match covering(start, end) {
        Some(e) if e.synced.contains(&shadow) && e.no_refresh(m, dedicated, buf_start, buf_len) => {
            PERIOD[p::REFRESH_SKIPPED].fetch_add(1, Relaxed);
            true
        }
        _ => false,
    }
}

/// The copy `shadow` (of `[buf_start, buf_start + buf_len)`) just took
/// `[from, to)` of title memory: every `cpu_access == 0` allocation whose
/// part in the copy lies wholly in it is taken by this copy.
pub(crate) fn mark_synced(shadow: u64, from: u64, to: u64, dedicated: bool, buf_start: u64, buf_len: u64) {
    let m = MODE.load(Relaxed);
    if m == 0 || from >= to || shadow == 0 || !ANY.load(Acquire) {
        return;
    }
    let buf_end = buf_start.saturating_add(buf_len);
    let (now, age) = (crate::frame::current(), MIN_AGE.load(Relaxed));
    let wanted = |e: &AllocEntry| {
        let (lo, hi) = (e.start.max(buf_start), e.end.min(buf_end));
        lo < hi
            && now >= e.born.saturating_add(age)
            && from <= lo
            && hi <= to
            && e.no_refresh(m, dedicated, buf_start, buf_len)
            && !e.synced.contains(&shadow)
    };
    // (Read first: in the steady state nothing is to be marked. At most
    // `SCAN` allocations are looked at: a refresh of a wide window marks what
    // its first ones are, later narrower ones the rest.)
    let any = {
        let map = ALLOCS.read().unwrap_or_else(|e| e.into_inner());
        let before = map.range(..from).next_back().map(|(_, e)| e).filter(|e| e.end > from);
        before.into_iter().chain(map.range(from..to).map(|(_, e)| e)).take(SCAN).any(wanted)
    };
    if !any {
        return;
    }
    let mut map = ALLOCS.write().unwrap_or_else(|e| e.into_inner());
    let first = map.range(..from).next_back().filter(|(_, v)| v.end > from).map_or(from, |(&k, _)| k);
    let mut changed = false;
    for (_, e) in map.range_mut(first..to).take(SCAN) {
        if !wanted(e) {
            continue;
        }
        if !e.any_synced() {
            adjust_synced_buckets(e.start, e.end, true);
        }
        // A third copy takes the place of the oldest.
        let slot = e.synced.iter().position(|&id| id == 0).unwrap_or(0);
        if slot == 0 && e.synced[0] != 0 {
            e.synced.rotate_left(1);
            e.synced[TAKERS - 1] = shadow;
        } else {
            e.synced[slot] = shadow;
        }
        PERIOD[p::MARKED].fetch_add(1, Relaxed);
        changed = true;
    }
    if changed {
        GENERATION.fetch_add(1, Release);
    }
}

/// Title memory `[addr, addr + len)` was written by us, remapped or freed:
/// every copy brings the allocations over it up again.
pub(crate) fn invalidate_synced(addr: u64, len: u64) {
    if len == 0 || !ANY.load(Acquire) {
        return;
    }
    let Some(end) = addr.checked_add(len) else {
        return;
    };
    let mut any_bucket = false;
    for_each_bucket(addr, end, |b| any_bucket |= SYNCED_IN_BUCKET[b].load(Relaxed) != 0);
    if !any_bucket {
        return;
    }
    let touched = |map: &BTreeMap<u64, AllocEntry>| {
        map.range(..addr).next_back().filter(|(_, v)| v.end > addr).map_or(addr, |(&k, _)| k)
    };
    let any = {
        let map = ALLOCS.read().unwrap_or_else(|e| e.into_inner());
        map.range(touched(&map)..end).any(|(_, e)| e.end > addr && e.any_synced())
    };
    if !any {
        return;
    }
    let mut map = ALLOCS.write().unwrap_or_else(|e| e.into_inner());
    let first = touched(&map);
    let mut changed = false;
    for (_, e) in map.range_mut(first..end) {
        if e.end > addr && e.any_synced() {
            e.synced = [0; TAKERS];
            adjust_synced_buckets(e.start, e.end, false);
            PERIOD[p::FORGOTTEN].fetch_add(1, Relaxed);
            changed = true;
        }
    }
    if changed {
        GENERATION.fetch_add(1, Release);
    }
}

// ---------------------------------------------------------------------------
// Picked writes and texture readback.

/// Whether `crate::picked` need not declare the copy of `[start, start + len)`.
pub(crate) fn skip_picked(start: u64, len: u64, dedicated: bool) -> bool {
    let m = MODE.load(Relaxed);
    if m == 0 || len == 0 || !ANY.load(Acquire) {
        return false;
    }
    let Some(end) = start.checked_add(len) else {
        return false;
    };
    if covering(start, end).is_some_and(|e| e.no_readback(m, dedicated, start, len)) {
        PERIOD[p::PICKED_SKIPPED].fetch_add(1, Relaxed);
        return true;
    }
    false
}

/// Whether a texture whose memory begins at `addr` need not be read back: it
/// lies in an allocation with `cpu_access & 2 == 0`.
pub(crate) fn skip_texture_readback(addr: u64) -> bool {
    if MODE.load(Relaxed) == 0 || addr == 0 || !ANY.load(Acquire) {
        return false;
    }
    match covering(addr, addr.saturating_add(1)) {
        Some(e) if (e.cpu_access & 2) == 0 => {
            PERIOD[p::TEX_SKIPPED].fetch_add(1, Relaxed);
            true
        }
        Some(_) => {
            PERIOD[p::TEX_KEPT].fetch_add(1, Relaxed);
            false
        }
        None => {
            PERIOD[p::TEX_UNKNOWN].fetch_add(1, Relaxed);
            false
        }
    }
}

// ---------------------------------------------------------------------------
// The line every 5 seconds.

/// Per frame since the last line, with the live allocations by `cpu_access`.
pub(crate) fn line(frames: f64) {
    let m = MODE.load(Relaxed);
    if m == 0 {
        return;
    }
    let c: [u64; p::N] = std::array::from_fn(|i| PERIOD[i].swap(0, Relaxed));
    let f = frames.max(1.0);
    let lc: [u64; 4] = std::array::from_fn(|i| LIVE_COUNT[i].load(Relaxed));
    let lb: [u64; 4] = std::array::from_fn(|i| LIVE_BYTES[i].load(Relaxed) >> 20);
    let pf = |i: usize| c[i] as f64 / f;
    tracing::info!(
        "surgical recomp [readback={m}] per frame: copy-backs skipped {:.0} ({:.2} MB) / split {:.0} / kept {:.0} (cpu reads {:.0}, mode-1 rule {:.0}); refreshes skipped {:.0}; texback skipped {:.0} / kept {:.0} (+{:.0} unknown); picked skipped {:.0}; taken {:.1}, forgotten {:.1}; live heap0/2 by cpu_access: gpu-only {} ({} MB), write {} ({} MB), read {} ({} MB), rw {} ({} MB){}",
        pf(p::BACK_SKIPPED),
        c[p::BACK_SKIPPED_BYTES] as f64 / f / (1 << 20) as f64,
        pf(p::BACK_SPLIT),
        pf(p::BACK_KEPT),
        pf(p::BACK_KEPT_READ),
        pf(p::BACK_KEPT_RULE),
        pf(p::REFRESH_SKIPPED),
        pf(p::TEX_SKIPPED),
        pf(p::TEX_KEPT),
        pf(p::TEX_UNKNOWN),
        pf(p::PICKED_SKIPPED),
        pf(p::MARKED),
        pf(p::FORGOTTEN),
        lc[0],
        lb[0],
        lc[1],
        lb[1],
        lc[2],
        lb[2],
        lc[3],
        lb[3],
        if ANY.load(Relaxed) { "" } else { " (no allocation told of yet: is the [mem] hook in?)" },
    );
}

#[cfg(test)]
// (Addresses as ReVIctory wrote them: 1 MiB buckets read at a glance.)
#[allow(clippy::unusual_byte_groupings)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    /// Leaves the module off and empty when a test ends (passed or not): the
    /// other tests of the crate run in the same process with it off.
    struct Off;

    impl Drop for Off {
        fn drop(&mut self) {
            reset(0);
            MIN_AGE.store(3, Relaxed);
        }
    }

    fn reset(mode: u8) {
        ALLOCS.write().unwrap().clear();
        for i in 0..4 {
            LIVE_COUNT[i].store(0, Relaxed);
            LIVE_BYTES[i].store(0, Relaxed);
        }
        for b in &SYNCED_IN_BUCKET {
            b.store(0, Relaxed);
        }
        ANY.store(false, Release);
        MODE.store(mode, Release);
        MIN_AGE.store(0, Relaxed);
        GENERATION.fetch_add(1, Release);
    }

    #[test]
    fn mode1_skips_gpu_only_page_isolated_and_dedicated_but_keeps_cpu_readback() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _off = Off;
        reset(1);
        on_alloc(0xd8000_0000, 0x28000, 0, 1); // page-isolated GPU-only
        on_alloc(0xd8010_0100, 0x800, 0, 1); // GPU-only, not page-isolated
        on_alloc(0xd8020_0000, 0x10000, 1, 1); // CPU-write
        on_alloc(0xd8030_0000, 0x4000, 2, 1); // CPU-read
        on_alloc(0xd8040_0000, 0x40000, 3, 1); // CPU-read-write

        assert_eq!(filter_gpu_write(0xd8000_0000, 0x28000, false, 0xd8000_0000, 0x400000), WriteFilter::SkipAll);
        assert_eq!(filter_gpu_write(0xd8010_0100, 0x800, false, 0xd8000_0000, 0x400000), WriteFilter::KeepWhole);
        assert_eq!(filter_gpu_write(0xd8010_0100, 0x800, true, 0xd8010_0100, 0x800), WriteFilter::SkipAll);
        assert_eq!(filter_gpu_write(0xd8020_0000, 0x10000, true, 0xd8020_0000, 0x10000), WriteFilter::KeepWhole);
        assert_eq!(filter_gpu_write(0xd8030_0000, 0x4000, true, 0xd8030_0000, 0x4000), WriteFilter::KeepWhole);
        assert_eq!(filter_gpu_write(0xd9999_0000, 0x4000, true, 0xd9999_0000, 0x4000), WriteFilter::KeepWhole);

        assert!(skip_texture_readback(0xd8000_0000));
        assert!(skip_texture_readback(0xd8020_0000));
        assert!(!skip_texture_readback(0xd8030_0000));
        assert!(!skip_texture_readback(0xd8040_0000));
        assert!(!skip_texture_readback(0xd9999_0000));

        on_free(0xd8000_0000);
        assert_eq!(filter_gpu_write(0xd8000_0000, 0x28000, false, 0xd8000_0000, 0x400000), WriteFilter::KeepWhole);
        assert!(!skip_texture_readback(0xd8000_0000));

        // Off: everything as before.
        MODE.store(0, Release);
        assert_eq!(filter_gpu_write(0xd8010_0100, 0x800, true, 0xd8010_0100, 0x800), WriteFilter::KeepWhole);
        assert!(!skip_texture_readback(0xd8020_0000));
    }

    #[test]
    fn wide_mixed_write_keeps_only_what_is_not_left() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _off = Off;
        reset(1);
        on_alloc(0xd5000_0000, 0x1000, 0, 1);
        on_alloc(0xd5000_1000, 0x1000, 2, 1);
        on_alloc(0xd5000_2000, 0x1000, 0, 1);
        assert_eq!(
            filter_gpu_write(0xd5000_0000, 0x4000, false, 0xd5000_0000, 0x400000),
            WriteFilter::KeepSubranges(vec![(0xd5000_1000, 0xd5000_2000), (0xd5000_3000, 0xd5000_4000)])
        );
    }

    #[test]
    fn realloc_without_free_replaces_and_mode2_skips_write_only() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _off = Off;
        reset(2);
        on_alloc(0xd6000_0000, 0x4000, 0, 1);
        assert_eq!(filter_gpu_write(0xd6000_0000, 0x4000, false, 0xd6000_0000, 0x400000), WriteFilter::SkipAll);
        on_alloc(0xd6000_0000, 0x4000, 2, 1);
        assert_eq!(filter_gpu_write(0xd6000_0000, 0x4000, false, 0xd6000_0000, 0x400000), WriteFilter::KeepWhole);
        on_alloc(0xd6010_0100, 0x200, 1, 1);
        assert_eq!(filter_gpu_write(0xd6010_0100, 0x200, false, 0xd6000_0000, 0x400000), WriteFilter::SkipAll);
        assert_eq!(LIVE_COUNT[0].load(Relaxed), 0);
        assert_eq!(LIVE_COUNT[2].load(Relaxed), 1);
    }

    #[test]
    fn takings_are_per_copy_and_forgotten_on_write() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _off = Off;
        reset(1);
        let (win, wlen) = (0xd7000_0000u64, 0x10_0000u64);
        on_alloc(0xd7000_0000, 0x4000, 0, 1);
        on_alloc(0xd7000_4000, 0x4000, 0, 1);
        on_alloc(0xd7000_8000, 0x4000, 1, 1);
        on_alloc(0xd7000_c100, 0x800, 0, 1); // not page-isolated

        assert!(!refresh_skippable(7, 0xd7000_0000, 0x4000, false, win, wlen));
        // Half of the first taken: not marked.
        mark_synced(7, 0xd7000_0000, 0xd7000_2000, false, win, wlen);
        assert!(!refresh_skippable(7, 0xd7000_0000, 0x2000, false, win, wlen));
        // Both taken whole by copy 7; the CPU-written and the unaligned not.
        mark_synced(7, 0xd7000_0000, 0xd7001_0000, false, win, wlen);
        assert!(refresh_skippable(7, 0xd7000_0000, 0x4000, false, win, wlen));
        assert!(refresh_skippable(7, 0xd7000_4000, 0x2000, false, win, wlen));
        assert!(!refresh_skippable(7, 0xd7000_8000, 0x4000, false, win, wlen));
        assert!(!refresh_skippable(7, 0xd7000_c100, 0x800, false, win, wlen));
        // Another copy of the same memory did not take it.
        assert!(!refresh_skippable(8, 0xd7000_0000, 0x4000, false, win, wlen));
        mark_synced(8, 0xd7000_0000, 0xd7000_4000, false, win, wlen);
        assert!(refresh_skippable(8, 0xd7000_0000, 0x4000, false, win, wlen));
        assert!(refresh_skippable(7, 0xd7000_0000, 0x4000, false, win, wlen));
        // A third copy takes the oldest's place.
        mark_synced(9, 0xd7000_0000, 0xd7000_4000, false, win, wlen);
        assert!(refresh_skippable(9, 0xd7000_0000, 0x4000, false, win, wlen));
        assert!(!refresh_skippable(7, 0xd7000_0000, 0x4000, false, win, wlen));

        // A write of ours over the first forgets it for every copy, not the second.
        invalidate_synced(0xd7000_1000, 0x100);
        assert!(!refresh_skippable(9, 0xd7000_0000, 0x4000, false, win, wlen));
        assert!(!refresh_skippable(8, 0xd7000_0000, 0x4000, false, win, wlen));
        assert!(refresh_skippable(7, 0xd7000_4000, 0x4000, false, win, wlen));
        // A free forgets it as well, and the bucket count goes back to 0.
        on_free(0xd7000_4000);
        assert!(!refresh_skippable(7, 0xd7000_4000, 0x4000, false, win, wlen));
        assert_eq!(SYNCED_IN_BUCKET[bucket_of(0xd7000_0000)].load(Relaxed), 0);
    }

    #[test]
    fn an_allocation_is_taken_only_frames_after_it_was_made() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _off = Off;
        reset(2);
        MIN_AGE.store(3, Relaxed);
        on_alloc(0xd3000_0000, 0x1000, 0, 1);
        mark_synced(5, 0xd3000_0000, 0xd3000_1000, true, 0xd3000_0000, 0x1000);
        assert!(!refresh_skippable(5, 0xd3000_0000, 0x1000, true, 0xd3000_0000, 0x1000));
        MIN_AGE.store(0, Relaxed);
        mark_synced(5, 0xd3000_0000, 0xd3000_1000, true, 0xd3000_0000, 0x1000);
        assert!(refresh_skippable(5, 0xd3000_0000, 0x1000, true, 0xd3000_0000, 0x1000));
    }

    #[test]
    fn mode1_refresh_of_unaligned_needs_a_dedicated_copy_mode2_does_not() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _off = Off;
        reset(1);
        on_alloc(0xd4000_0100, 0x800, 0, 1);
        // A dedicated copy of exactly the allocation.
        mark_synced(3, 0xd4000_0100, 0xd4000_0900, true, 0xd4000_0100, 0x800);
        assert!(refresh_skippable(3, 0xd4000_0200, 0x100, true, 0xd4000_0100, 0x800));
        // A window over it: not in mode 1.
        mark_synced(4, 0xd4000_0000, 0xd4001_0000, false, 0xd4000_0000, 0x10000);
        assert!(!refresh_skippable(4, 0xd4000_0200, 0x100, false, 0xd4000_0000, 0x10000));
        MODE.store(2, Release);
        mark_synced(4, 0xd4000_0000, 0xd4001_0000, false, 0xd4000_0000, 0x10000);
        assert!(refresh_skippable(4, 0xd4000_0200, 0x100, false, 0xd4000_0000, 0x10000));
        // A range that runs past the allocation is never skipped.
        assert!(!refresh_skippable(4, 0xd4000_0800, 0x200, false, 0xd4000_0000, 0x10000));
    }
}
