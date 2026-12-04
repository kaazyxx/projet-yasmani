//! Surgical recompilation of hot title functions in native Rust
//! (`YASMANI_RECOMP`, off by default).
//!
//! From ReVIctory by ReTerryDavis (GPL-3.0, `crates/victory-recomp`, see
//! its `docs/surgical-recomp.md`): rather than lifting the whole x86-64 image
//! (it is already native code), selected hot functions of the title are
//! replaced whole with clean-room Rust implementations of the same Windows
//! x64 ABI. Every target's first bytes are checked against the known build
//! before a 5-byte `jmp rel32` to a 14-byte `jmp qword [rip]` stub (every
//! register, flag and the stack left as they are) is written at its entry. A
//! function whose bytes differ (another build, or another patch of ours) is
//! left alone and said so; nothing stops the run.
//!
//! Phase A, the groups that need nothing of the GPU side (16 functions):
//!
//! - [`sync`] (5): `vic_CriticalSectionLock` (`+0x4b40`), `vic_MpmcPriorityPop`
//!   (`+0x4d9d9f0`), `vic_MpmcDrainQueue` (`+0x4d9d900`), `vic_MarkStreamingBit`
//!   (`+0x4d9ed60`), `vic_MarkStreamingBitRaw` (`+0x4d9edf0`).
//! - [`lookup`] (2): `vic_LookupShaderParamSet` (`+0x1d7580`),
//!   `vic_OpenHashLookupU32` (`+0x47dc0`).
//! - [`alloc`] (3): `vic_AllocLcmBump` (`+0x31e30`), `vic_AlignDownRel`
//!   (`+0x55b0c00`), `vic_AlignUpRel` (`+0x55b0890`).
//! - [`lod`] (2): `vic_ComputeLodScale` (`+0x5070530`), `vic_GetLodMultipliers`
//!   (`+0x1a7930`).
//! - [`ring`] (4): the constant ring's bump allocator, page-user counter and
//!   its graphics and compute entries (`+0x4d9d9a0`, `+0x4d9f420`,
//!   `+0x4d9f3e0`, `+0x4e32420`). `YASMANI_CBV_ALIGN` changes the alignment
//!   its callers pass (`+0x4d9f530` and others), not these functions, so both
//!   can be on together.
//! - [`render`] (3): `vic_ClearBoundDescriptorSlots` (`+0x4da9ec0`, AVX2),
//!   `vic_IndirectDrawDispatch` (`+0x4e33e10`), `vic_IndirectDrawOffset`
//!   (`+0x555e800`).
//!
//! Phase B:
//!
//! - [`mem`] (2, `YASMANI_RECOMP_READBACK=1|2`): `vic_AllocResourceMemoryFromHeap0or2`
//!   (`+0x2474690`) and `vic_FreeResourceMemoryFromHeap0or2` (`+0x1086b0`)
//!   tell `yasmani-gpu`'s `recomp_mem` each Heap 0/2 allocation's
//!   `cpu_access`, which lets copy-backs, refreshes and texture readbacks of
//!   memory the title's CPU never reads go. Both or neither.
//!
//! Not here: ReVIctory's descriptor-table fillers (`tables`) and the three
//! render binders, which feed its GPU side's descriptor marks (here the
//! heap hooks, `yasmani_loader::heap_sites`, hook the same stores).
//!
//! Two of these functions read the title's thread-local block
//! (`mov r64, gs:[0x58]`): the replacements read `TLS array[index]` with the
//! index the loader kept (`yasmani_loader::detour::image_tls_index`), which is
//! what the loader's TLS redirect gives the title's own loads. Their checked
//! bytes stop before that load, so the check passes after the redirect.

pub mod alloc;
pub mod lod;
pub mod lookup;
pub mod mem;
pub mod render;
pub mod ring;
pub mod sync;

/// What became of replacing one title function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecompStatus {
    /// Prologue matched and tail-jump detour installed.
    Done,
    /// The title's bytes at the target offset did not match (another build).
    Differs,
    /// Outside the image, out of reach, or Windows refused protection change.
    Failed(&'static str),
}

/// The groups asked for (`YASMANI_RECOMP` and the per-group overrides).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Config {
    pub sync: bool,
    pub lookup: bool,
    pub alloc: bool,
    pub lod: bool,
    pub ring: bool,
    pub render: bool,
    /// The memory classification (`mem`): `0` off, `1` conservative, `2` aggressive.
    pub readback: u8,
}

/// The groups, as named in `YASMANI_RECOMP` and `YASMANI_RECOMP_<GROUP>`.
pub const GROUPS: [&str; 6] = ["sync", "lookup", "alloc", "lod", "ring", "render"];

impl Config {
    /// Every group on (readback mode 1).
    pub const ALL: Self = Self { sync: true, lookup: true, alloc: true, lod: true, ring: true, render: true, readback: 1 };

    /// Whether any group is on.
    pub fn any(self) -> bool {
        self.sync || self.lookup || self.alloc || self.lod || self.ring || self.render || self.readback > 0
    }

    fn group(&mut self, name: &str) -> Option<&mut bool> {
        Some(match name {
            "sync" | "locks" => &mut self.sync,
            "lookup" | "hash" => &mut self.lookup,
            "alloc" | "lcm" => &mut self.alloc,
            "lod" => &mut self.lod,
            "ring" | "constants" => &mut self.ring,
            "render" | "bind" => &mut self.render,
            _ => return None,
        })
    }

    /// The groups from the master switch's value (`1`/`all`/`on`: all, with
    /// readback mode 1; `2`: all, with readback mode 2; `0`/`off`; or a list
    /// such as `sync,lookup,readback`), then each group's own switch (`1`/`0`;
    /// `YASMANI_RECOMP_READBACK=0|1|2`) over it: `get(name)` reads a variable.
    pub fn parse(get: impl Fn(&str) -> Option<String>) -> Self {
        let mut cfg = Self::default();
        if let Some(spec) = get("YASMANI_RECOMP") {
            for part in spec.split([',', ';', ' ']).map(str::trim).filter(|s| !s.is_empty()) {
                let part = part.to_ascii_lowercase();
                match part.as_str() {
                    "1" | "on" | "all" | "true" | "yes" => cfg = Self::ALL,
                    "2" => cfg = Self { readback: 2, ..Self::ALL },
                    "0" | "off" | "false" | "no" | "none" => cfg = Self::default(),
                    "readback" | "mem" => cfg.readback = cfg.readback.max(1),
                    name => {
                        if let Some(on) = cfg.group(name) {
                            *on = true;
                        }
                    }
                }
            }
        }
        for name in GROUPS {
            let var = format!("YASMANI_RECOMP_{}", name.to_ascii_uppercase());
            if let Some(v) = get(&var).as_deref().and_then(parse_bool)
                && let Some(on) = cfg.group(name)
            {
                *on = v;
            }
        }
        if let Some(mode) = get("YASMANI_RECOMP_READBACK").as_deref().and_then(parse_readback) {
            cfg.readback = mode;
        }
        cfg
    }

    /// [`Config::parse`] over the process's environment.
    pub fn from_env() -> Self {
        Self::parse(|k| std::env::var(k).ok())
    }
}

fn parse_readback(s: &str) -> Option<u8> {
    match s.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(0),
        "1" | "on" | "true" | "yes" | "safe" => Some(1),
        "2" | "all" | "aggressive" => Some(2),
        _ => None,
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// How many functions of each group were replaced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Applied {
    pub sync: usize,
    pub lookup: usize,
    pub alloc: usize,
    pub lod: usize,
    pub ring: usize,
    pub render: usize,
    /// The readback mode in force: `0` unless both `mem` functions were replaced.
    pub readback_mode: u8,
}

impl Applied {
    /// Functions replaced in all.
    pub fn total(self) -> usize {
        self.sync + self.lookup + self.alloc + self.lod + self.ring + self.render + if self.readback_mode > 0 { 2 } else { 0 }
    }
}

/// A target function in the title image to replace with a compiled Rust
/// function of matching Windows x64 ABI.
pub struct FunctionTarget {
    pub name: &'static str,
    pub offset: usize,
    pub prologue: &'static [u8],
    pub replacement: usize,
}

/// Builds a 14-byte zero-clobber indirect absolute tail jump:
/// `jmp qword ptr [rip + 0]` followed by the 64-bit destination address.
/// Preserves every GPR, XMM/YMM register, flag, and stack alignment.
pub fn tail_jump_stub(target: usize) -> [u8; 14] {
    let mut out = [0u8; 14];
    out[..6].copy_from_slice(&[0xff, 0x25, 0x00, 0x00, 0x00, 0x00]);
    out[6..14].copy_from_slice(&(target as u64).to_le_bytes());
    out
}

/// Executable stub memory within ±2 GiB of the title image, so the 5-byte
/// `jmp rel32` at each target reaches its stub.
#[cfg(windows)]
pub(crate) struct DetourPool {
    base: usize,
    used: usize,
}

#[cfg(windows)]
impl DetourPool {
    pub(crate) fn new(near_addr: usize) -> Option<Self> {
        Some(Self { base: yasmani_loader::detour::near(near_addr)?, used: 0 })
    }

    /// Writes a [`tail_jump_stub`] to `replacement` in 16-byte aligned room
    /// of the pool: its address.
    pub(crate) fn emit_tail_jump(&mut self, replacement: usize) -> Option<usize> {
        let stub = tail_jump_stub(replacement);
        let align_len = stub.len().next_multiple_of(16);
        if self.used + align_len > yasmani_loader::detour::STUBS_LEN {
            return None;
        }
        let addr = self.base + self.used;
        // SAFETY: `self.base` is RWX memory of `STUBS_LEN` bytes from
        // `detour::near`, owned by this pool, which nothing runs yet.
        unsafe {
            std::ptr::copy_nonoverlapping(stub.as_ptr(), addr as *mut u8, stub.len());
        }
        self.used += align_len;
        Some(addr)
    }
}

/// Checks `target.prologue` at `base + target.offset`, writing nothing.
///
/// # Safety
/// The image of `size` bytes at `base` is mapped and readable.
#[cfg(windows)]
pub(crate) unsafe fn verify_target(base: usize, size: usize, target: &FunctionTarget) -> RecompStatus {
    if target.prologue.len() < 5 {
        return RecompStatus::Failed("prologue signature shorter than 5-byte jump");
    }
    // SAFETY: delegated to caller.
    match unsafe { yasmani_loader::detour::matches(base, size, target.offset, target.prologue) } {
        Err(why) => RecompStatus::Failed(why),
        Ok(false) => RecompStatus::Differs,
        Ok(true) => RecompStatus::Done,
    }
}

/// Writes a 5-byte `jmp rel32` at `base + target.offset` to a
/// [`tail_jump_stub`] in `pool` that goes on to `target.replacement`.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread executes
/// `base + target.offset` yet. `target.replacement` must point to a valid
/// `extern "win64"` function with matching ABI that does not unwind.
#[cfg(windows)]
pub(crate) unsafe fn install_detour(base: usize, size: usize, pool: &mut DetourPool, target: &FunctionTarget) -> RecompStatus {
    // SAFETY: delegated to caller.
    let verified = unsafe { verify_target(base, size, target) };
    if verified != RecompStatus::Done {
        return verified;
    }
    let at = base + target.offset;
    let Some(stub_addr) = pool.emit_tail_jump(target.replacement) else {
        return RecompStatus::Failed("no room in detour pool");
    };
    let Some(jump) = yasmani_loader::detour::jump(at, stub_addr) else {
        return RecompStatus::Failed("detour stub out of rel32 reach");
    };
    // SAFETY: verified >= 5 bytes inside the mapped image, no thread running yet.
    match unsafe { yasmani_loader::detour::write_code(at, &jump) } {
        Ok(()) => RecompStatus::Done,
        Err(why) => RecompStatus::Failed(why),
    }
}

/// Constant-ring allocations made by the Rust entries so far:
/// `(fast, slow, page-user increments)`.
pub fn ring_stats() -> (u64, u64, u64) {
    ring::ring_stats()
}

/// Applies the groups `YASMANI_RECOMP` asks for to the title image at
/// `[base, base + size)`. `mem_cbs`: where the `mem` group tells of each
/// allocation (`yasmani-gpu`'s `recomp_mem::on_alloc` / `on_free`); the
/// caller sets that module's mode to [`Applied::readback_mode`].
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped for the life of the
/// process and no thread runs its code yet; `mem_cbs` are 0 or `'static`
/// functions of the types [`mem::Callbacks`] names.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize, mem_cbs: mem::Callbacks) -> Applied {
    // SAFETY: delegated to caller.
    unsafe { apply_with_config(base, size, Config::from_env(), mem_cbs) }
}

/// Applies the groups `cfg` names.
///
/// # Safety
/// As [`apply_asked`].
#[cfg(windows)]
pub unsafe fn apply_with_config(base: usize, size: usize, cfg: Config, mem_cbs: mem::Callbacks) -> Applied {
    if !cfg.any() {
        return Applied::default();
    }
    let Some(mut pool) = DetourPool::new(base) else {
        println!("surgical recomp: no memory for code near the title image; nothing replaced");
        tracing::warn!("surgical recomp: could not allocate executable stub pool near title image");
        return Applied::default();
    };
    let mut applied = Applied::default();
    let say = |group: &str, replaced: usize, of: usize, what: &str| {
        let tail = if replaced < of { " (the others' bytes differ: left as they are, see the log)" } else { "" };
        println!("surgical recomp [{group}]: {replaced} of {of} {what} replaced in Rust{tail}");
        tracing::info!(group, replaced, of, "surgical recomp: {what} replaced in Rust");
    };
    // SAFETY (all below): delegated to caller.
    if cfg.sync {
        applied.sync = unsafe { sync::apply(base, size, &mut pool) };
        say("sync", applied.sync, 5, "lock/MPMC/streaming-bit functions");
    }
    if cfg.lookup {
        applied.lookup = unsafe { lookup::apply(base, size, &mut pool) };
        say("lookup", applied.lookup, 2, "hot lookup functions");
    }
    if cfg.alloc {
        applied.alloc = unsafe { alloc::apply(base, size, &mut pool) };
        say("alloc", applied.alloc, 3, "LCM-bump & relative-align functions");
    }
    if cfg.lod {
        applied.lod = unsafe { lod::apply(base, size, &mut pool) };
        say("lod", applied.lod, 2, "LOD scale & multiplier functions");
    }
    if cfg.ring {
        // (min_align 1: `YASMANI_CBV_ALIGN` raises the alignment at the
        // callers, which these entries pass on as they are.)
        applied.ring = unsafe { ring::install(base, size, 1, &mut pool) }.0;
        say("ring", applied.ring, 4, "constant-ring functions");
    }
    if cfg.render {
        applied.render = unsafe { render::apply(base, size, &mut pool) };
        say("render", applied.render, 3, "slot-clear/indirect-draw functions");
    }
    if cfg.readback > 0 {
        let ok = unsafe { mem::install(base, size, mem_cbs, &mut pool) };
        applied.readback_mode = if ok { cfg.readback } else { 0 };
        if ok {
            println!(
                "surgical recomp [mem]: Heap 0/2 resource alloc + free replaced in Rust (readback mode {}: {})",
                cfg.readback,
                if cfg.readback >= 2 { "aggressive" } else { "conservative" }
            );
            tracing::info!(mode = cfg.readback, "surgical recomp [mem]: active");
        } else {
            println!("surgical recomp [mem]: the allocator's bytes differ, left as they are: readback classification off");
            tracing::warn!("surgical recomp [mem]: prologue verification failed; readback classification off");
        }
    }
    applied
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(vars: &[(&str, &str)]) -> Config {
        Config::parse(|k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned()))
    }

    #[test]
    fn config_parsing() {
        let none = Config::default();
        assert_eq!(parse(&[]), none);
        assert!(!parse(&[]).any());
        assert_eq!(parse(&[("YASMANI_RECOMP", "1")]), Config::ALL);
        assert_eq!(parse(&[("YASMANI_RECOMP", "all")]), Config::ALL);
        assert_eq!(parse(&[("YASMANI_RECOMP", "ON")]), Config::ALL);
        assert_eq!(parse(&[("YASMANI_RECOMP", "2")]), Config { readback: 2, ..Config::ALL });
        assert_eq!(Config::ALL.readback, 1);
        assert_eq!(parse(&[("YASMANI_RECOMP", "readback")]), Config { readback: 1, ..none });
        assert_eq!(parse(&[("YASMANI_RECOMP_READBACK", "2")]), Config { readback: 2, ..none });
        assert!(parse(&[("YASMANI_RECOMP_READBACK", "1")]).any());
        assert_eq!(parse(&[("YASMANI_RECOMP", "1"), ("YASMANI_RECOMP_READBACK", "0")]), Config { readback: 0, ..Config::ALL });
        assert_eq!(parse(&[("YASMANI_RECOMP", "2"), ("YASMANI_RECOMP_READBACK", "aggressive")]).readback, 2);
        assert_eq!(parse(&[("YASMANI_RECOMP", "1"), ("YASMANI_RECOMP_READBACK", "x")]).readback, 1);
        assert_eq!(parse(&[("YASMANI_RECOMP", "0")]), none);
        assert_eq!(parse(&[("YASMANI_RECOMP", "nonsense")]), none);
        assert_eq!(
            parse(&[("YASMANI_RECOMP", "sync, Lookup;alloc tables")]),
            Config { sync: true, lookup: true, alloc: true, ..none }
        );
        assert_eq!(parse(&[("YASMANI_RECOMP", "ring,render,lod")]), Config { ring: true, render: true, lod: true, ..none });
        // Per-group overrides win over the master switch, either way.
        assert_eq!(
            parse(&[("YASMANI_RECOMP", "1"), ("YASMANI_RECOMP_RING", "0"), ("YASMANI_RECOMP_RENDER", "off")]),
            Config { ring: false, render: false, ..Config::ALL }
        );
        assert_eq!(parse(&[("YASMANI_RECOMP_LOD", "1")]), Config { lod: true, ..none });
        assert_eq!(parse(&[("YASMANI_RECOMP", "0"), ("YASMANI_RECOMP_SYNC", "yes")]), Config { sync: true, ..none });
        // A value that is no switch leaves the group as the master set it.
        assert_eq!(parse(&[("YASMANI_RECOMP", "1"), ("YASMANI_RECOMP_ALLOC", "maybe")]), Config::ALL);
        // `0` later in a list turns off what came before it.
        assert_eq!(parse(&[("YASMANI_RECOMP", "sync,0,lod")]), Config { lod: true, ..none });
    }

    #[test]
    fn tail_jump_stub_encoding() {
        let addr = 0x1122_3344_5566_7788usize;
        let stub = tail_jump_stub(addr);
        assert_eq!(&stub[..6], &[0xff, 0x25, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(u64::from_le_bytes(stub[6..14].try_into().unwrap()), addr as u64);
    }

    /// Every target with its size in the title (ReVIctory's table).
    const TARGETS: [(&str, usize, usize, &[u8]); 16] = [
        ("vic_CriticalSectionLock", sync::CRIT_SECTION_LOCK_RVA, 201, sync::CRIT_SECTION_LOCK_PROLOGUE),
        ("vic_MpmcPriorityPop", sync::MPMC_PRIORITY_POP_RVA, 88, sync::MPMC_PRIORITY_POP_PROLOGUE),
        ("vic_MpmcDrainQueue", sync::MPMC_DRAIN_QUEUE_RVA, 140, sync::MPMC_DRAIN_QUEUE_PROLOGUE),
        ("vic_MarkStreamingBit", sync::MARK_STREAMING_BIT_RVA, 53, sync::MARK_STREAMING_BIT_PROLOGUE),
        ("vic_MarkStreamingBitRaw", sync::MARK_STREAMING_RAW_RVA, 93, sync::MARK_STREAMING_RAW_PROLOGUE),
        ("vic_LookupShaderParamSet", lookup::LOOKUP_SHADER_PARAM_RVA, 94, lookup::LOOKUP_SHADER_PARAM_PROLOGUE),
        ("vic_OpenHashLookupU32", lookup::OPEN_HASH_LOOKUP_U32_RVA, 161, lookup::OPEN_HASH_LOOKUP_U32_PROLOGUE),
        ("vic_AllocLcmBump", alloc::ALLOC_LCM_BUMP_RVA, 684, alloc::ALLOC_LCM_BUMP_PROLOGUE),
        ("vic_AlignDownRel", alloc::ALIGN_DOWN_REL_RVA, 16, alloc::ALIGN_DOWN_REL_PROLOGUE),
        ("vic_AlignUpRel", alloc::ALIGN_UP_REL_RVA, 45, alloc::ALIGN_UP_REL_PROLOGUE),
        ("vic_ComputeLodScale", lod::COMPUTE_LOD_SCALE_RVA, 104, lod::COMPUTE_LOD_SCALE_PROLOGUE),
        ("vic_GetLodMultipliers", lod::GET_LOD_MULTIPLIERS_RVA, 312, lod::GET_LOD_MULTIPLIERS_PROLOGUE),
        ("vic_ConstantRingBumpAllocFast", ring::RING_BUMP_FAST_RVA, 69, ring::BUMP_FAST_PROLOGUE),
        ("vic_ConstantRingIncPageUsers", ring::RING_INC_USERS_RVA, 39, ring::INC_USERS_PROLOGUE),
        ("vic_ConstantRingAllocGraphics", ring::RING_ALLOC_GFX_RVA, 30, ring::ALLOC_GFX_PROLOGUE),
        ("vic_ConstantRingAllocCompute", ring::RING_ALLOC_CMP_RVA, 30, ring::ALLOC_CMP_PROLOGUE),
    ];
    const MEM_TARGETS: [(&str, usize, usize, &[u8]); 2] = [
        ("vic_AllocResourceMemoryFromHeap0or2", mem::ALLOC_HEAP0OR2_RVA, 61, mem::ALLOC_HEAP0OR2_PROLOGUE),
        ("vic_FreeResourceMemoryFromHeap0or2", mem::FREE_HEAP0OR2_RVA, 61, mem::FREE_HEAP0OR2_PROLOGUE),
    ];
    const RENDER_TARGETS: [(&str, usize, usize, &[u8]); 3] = [
        ("vic_ClearBoundDescriptorSlots", render::CLEAR_BOUND_SLOTS_RVA, 129, render::CLEAR_BOUND_SLOTS_PROLOGUE),
        ("vic_IndirectDrawDispatch", render::INDIRECT_DRAW_DISPATCH_RVA, 497, render::INDIRECT_DRAW_DISPATCH_PROLOGUE),
        ("vic_IndirectDrawOffset", render::INDIRECT_DRAW_OFFSET_RVA, 475, render::INDIRECT_DRAW_OFFSET_PROLOGUE),
    ];

    /// The places our loader's other patches write (image offset, bytes),
    /// by name.
    #[cfg(windows)]
    fn our_patches() -> Vec<(String, usize, usize)> {
        let mut ours: Vec<(String, usize, usize)> = Vec::new();
        for s in yasmani_loader::heap_sites::sites() {
            ours.push((format!("heap hook {}", s.name), s.window, usize::from(s.len)));
        }
        for s in &yasmani_loader::frame_rate::SITES {
            ours.push(("frame rate".into(), s.at, s.len));
        }
        for b in yasmani_game::KNOWN_BUILDS {
            if let Some(c) = &b.cbv_align {
                for p in c.pool.iter().chain(c.heap_shifts).chain([&c.view_block]) {
                    ours.push((format!("cbv align {}", p.name), p.rva as usize, p.expect.len()));
                }
                for d in c.heap_rounds {
                    ours.push((format!("cbv align {}", d.name), d.rva as usize, d.expect.len()));
                }
            }
            for &w in b.write_sites {
                // (an `or byte [reg+disp], imm8`: at most 8 bytes)
                ours.push(("write site".into(), w as usize, 8));
            }
        }
        ours
    }

    /// The title patches ported from ReVIctory beside the recompilation
    /// (`YASMANI_TITLE_SUBMIT_MERGE`, `YASMANI_LOD_SCALE`): the bytes each
    /// writes over in the title.
    #[cfg(windows)]
    fn title_patches() -> Vec<(String, usize, usize)> {
        let m = &yasmani_loader::submit_merge::TITLE;
        let lod = &yasmani_loader::detail::LOD_SCALE;
        vec![
            ("submit merge".into(), m.window_at + m.site, 7),
            ("LOD scale".into(), lod.at, lod.bytes.len()),
        ]
    }

    /// No byte another patch of ours writes lies in a function replaced
    /// whole: its change would be lost with the function. (The TLS redirect
    /// is the exception the module docs explain; the console-instruction
    /// patches are made only where the title's code runs, and a replaced
    /// function's code no longer runs.)
    #[cfg(windows)]
    #[test]
    fn no_other_patch_of_ours_lies_in_a_replaced_function() {
        let mut ours = our_patches();
        assert!(ours.len() > 40, "the lists of our patches were not found");
        ours.extend(title_patches());
        let m = &yasmani_loader::submit_merge::TITLE;
        ours.push(("submit merge window".into(), m.window_at, m.window.len()));
        ours.push(("submit merge flush call".into(), m.solo_at, m.solo_head.len()));
        for (name, rva, size, _) in TARGETS.iter().chain(&RENDER_TARGETS).chain(&MEM_TARGETS) {
            for (what, at, len) in &ours {
                assert!(at + len <= *rva || *at >= rva + size, "{what} at {at:#x}+{len} lies in {name} ({rva:#x}+{size})");
            }
        }
    }

    /// The title patches ported beside it meet none of our other patches,
    /// nor one another; and the bytes the submit merge compares (from the
    /// type test to the call of the flush list, and that call's first bytes)
    /// hold none of our other patches either, which would change them first.
    #[cfg(windows)]
    #[test]
    fn the_ported_title_patches_meet_no_other_patch_of_ours() {
        let ours = our_patches();
        assert!(ours.len() > 40, "the lists of our patches were not found");
        let m = &yasmani_loader::submit_merge::TITLE;
        let mut checked = title_patches();
        checked.push(("submit merge window".into(), m.window_at, m.window.len()));
        checked.push(("submit merge flush call".into(), m.solo_at, m.solo_head.len()));
        let lod = &yasmani_loader::detail::LOD_SCALE;
        for (name, rva, size) in &checked {
            for (what, at, len) in &ours {
                assert!(at + len <= *rva || *at >= rva + size, "{what} at {at:#x}+{len} lies in {name} ({rva:#x}+{size})");
            }
        }
        let (a, b) = (m.window_at..m.window_at + m.window.len(), lod.at..lod.at + lod.bytes.len());
        assert!(a.end <= b.start || b.end <= a.start, "the two ported patches meet");
    }

    #[cfg(windows)]
    #[test]
    fn detour_transfers_control_with_full_win64_abi() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

        extern "win64" fn replacement(a: u64, b: u64, c: u64, d: u64) -> u64 {
            a.wrapping_mul(3).wrapping_add(b.wrapping_mul(5)).wrapping_add(c.wrapping_mul(7)).wrapping_add(d.wrapping_mul(11))
        }

        const ORIG: [u8; 16] = [0x48, 0x83, 0xec, 0x28, 0x31, 0xc0, 0x48, 0x83, 0xc4, 0x28, 0xc3, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc];
        // SAFETY: our own RWX allocation, released at the end.
        unsafe {
            let mem = VirtualAlloc(std::ptr::null(), 0x10000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            assert!(!mem.is_null());
            let off = 0x1000usize;
            std::ptr::copy_nonoverlapping(ORIG.as_ptr(), mem.add(off), ORIG.len());

            let mut pool = DetourPool::new(mem as usize).expect("detour pool");
            let target = FunctionTarget {
                name: "test_fn",
                offset: off,
                prologue: &ORIG[..11],
                replacement: replacement as *const () as usize,
            };
            assert_eq!(install_detour(mem as usize, 0x10000, &mut pool, &target), RecompStatus::Done);

            let f: extern "win64" fn(u64, u64, u64, u64) -> u64 = std::mem::transmute(mem.add(off));
            assert_eq!(f(2, 3, 5, 7), 2 * 3 + 3 * 5 + 5 * 7 + 7 * 11);

            // Patched once: the bytes now differ, a second install leaves them.
            assert_eq!(install_detour(mem as usize, 0x10000, &mut pool, &target), RecompStatus::Differs);
            // Outside the image: refused, nothing written.
            let outside = FunctionTarget { offset: 0x10000 - 4, ..target };
            assert!(matches!(install_detour(mem as usize, 0x10000, &mut pool, &outside), RecompStatus::Failed(_)));

            VirtualFree(mem.cast(), 0, MEM_RELEASE);
        }
    }

    /// With `YASMANI_TEST_GAME_EXE` naming the title's executable, every
    /// target's checked bytes are read from the file and compared (nothing
    /// of the file is kept or printed).
    #[test]
    fn real_title_prologues_match_when_game_exe_env_set() {
        let Ok(path) = std::env::var("YASMANI_TEST_GAME_EXE") else {
            return;
        };
        let bytes = std::fs::read(&path).expect("read YASMANI_TEST_GAME_EXE");
        let pe_off = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
        let num_sec = u16::from_le_bytes(bytes[pe_off + 6..pe_off + 8].try_into().unwrap()) as usize;
        let opt_sz = u16::from_le_bytes(bytes[pe_off + 20..pe_off + 22].try_into().unwrap()) as usize;
        let sec_start = pe_off + 24 + opt_sz;
        let sections: Vec<(usize, usize, usize, usize)> = (0..num_sec)
            .map(|i| {
                let s = &bytes[sec_start + i * 40..sec_start + (i + 1) * 40];
                let vs = u32::from_le_bytes(s[8..12].try_into().unwrap()) as usize;
                let va = u32::from_le_bytes(s[12..16].try_into().unwrap()) as usize;
                let rs = u32::from_le_bytes(s[16..20].try_into().unwrap()) as usize;
                let rp = u32::from_le_bytes(s[20..24].try_into().unwrap()) as usize;
                (va, vs, rp, rs)
            })
            .collect();
        let rva_bytes = |rva: usize, len: usize| -> &[u8] {
            for &(va, vs, rp, rs) in &sections {
                if rva >= va && rva + len <= va + vs.max(rs) {
                    let off = rp + (rva - va);
                    return &bytes[off..off + len];
                }
            }
            panic!("RVA {rva:#x} not found in any PE section");
        };
        for (name, rva, _, expected) in TARGETS.iter().chain(&RENDER_TARGETS).chain(&MEM_TARGETS) {
            assert!(rva_bytes(*rva, expected.len()) == *expected, "{name} prologue mismatch at {rva:#x}");
        }
        // The title patches ported beside it.
        let m = &yasmani_loader::submit_merge::TITLE;
        assert!(rva_bytes(m.window_at, m.window.len()) == m.window, "submit merge window mismatch");
        assert!(rva_bytes(m.solo_at, m.solo_head.len()) == m.solo_head, "submit merge flush call mismatch");
        let lod = &yasmani_loader::detail::LOD_SCALE;
        assert!(rva_bytes(lod.at, lod.bytes.len()) == lod.bytes, "LOD scale site mismatch");
    }
}
