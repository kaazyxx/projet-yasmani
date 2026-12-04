//! Ported from ReVIctory by ReTerryDavis (GPL-3.0, `crates/victory-recomp/src/render.rs`),
//! the three render-thread functions that need nothing of the GPU side:
//!
//! - `vic_ClearBoundDescriptorSlots` (`+0x4da9ec0`, 129 B): scans the
//!   contiguous 18 KiB pointer array `0xdb40..0x12180` (2,248 pointers = 562 ×
//!   32-byte AVX2 vectors) with `_mm256_testz_si256` instead of 2,248 scalar
//!   qword loads + branches.
//! - `vic_IndirectDrawDispatch` (`+0x4e33e10`, 497 B) and
//!   `vic_IndirectDrawOffset` (`+0x555e800`, 475 B): the shared dirty-state
//!   flush with single `fetch_add`/`fetch_sub` (`LOCK XADD`) in place of two
//!   `LOCK CMPXCHG` retry loops, then the command list's own `ExecuteIndirect`
//!   (vtable slot `0x1e8`), as the title calls it.
//!
//! Left out (phase B): `vic_BindShaderMaterialParams` and the two descriptor
//! table binders, which call into the replaced table fillers and the
//! descriptor marks of ReVIctory's GPU side.

use std::sync::atomic::{
    AtomicU32, AtomicUsize,
    Ordering::{AcqRel, Relaxed},
};

use super::{FunctionTarget, RecompStatus};

// ---------------------------------------------------------------------------
// Image offsets & verified prologue signatures (game_scarlett_master.exe 1.0.2.1).

pub const CLEAR_BOUND_SLOTS_RVA: usize = 0x4da_9ec0;
pub const INDIRECT_DRAW_DISPATCH_RVA: usize = 0x4e3_3e10;
pub const INDIRECT_DRAW_OFFSET_RVA: usize = 0x555_e800;

const HEAP_BASE_PTR_RVA: usize = 0x75d_f140;
const INDIRECT_ARG_BUF_RVA: usize = 0x75d_f108;
const INDIRECT_CMD_SIG_RVA: usize = 0x75e_75f8;

const FLUSH_STATE_LIGHT_RVA: usize = 0x003_2130;
const FLUSH_STATE_FULL_RVA: usize = 0x003_2520;
const CLEAR_SLOTS_PRE_RVA: usize = 0x4e8_aa10;
const RELEASE_BOUND_SLOT_RVA: usize = 0x4da_9f50;
const GFX_ENSURE_CMDLIST_RVA: usize = 0x018_8430;
const GFX_PRE_BIND_RVA: usize = 0x4e3_4010;

pub(crate) const CLEAR_BOUND_SLOTS_PROLOGUE: &[u8] = &[
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce, 0xe8, 0x42, 0x0b,
    0x0e, 0x00, 0xbf, 0x40, 0xdb, 0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x2e,
];

pub(crate) const INDIRECT_DRAW_DISPATCH_PROLOGUE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48,
    0x83, 0xec, 0x40, 0x48, 0x8b, 0xb9, 0xc8, 0x27, 0x01, 0x00, 0x44, 0x89,
];

pub(crate) const INDIRECT_DRAW_OFFSET_PROLOGUE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec,
    0x38, 0x48, 0x8b, 0xb9, 0xc8, 0x27, 0x01, 0x00, 0x48, 0x89, 0xd6, 0x48,
];

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

type VoidCtxFn = unsafe extern "win64" fn(*mut u8);

// ---------------------------------------------------------------------------
// 1. `vic_ClearBoundDescriptorSlots` (`+0x4da9ec0`) with AVX2 zero-skipping.

type ClearPreFn = unsafe extern "win64" fn(*mut u8);
type ReleaseSlotFn = unsafe extern "win64" fn(*mut u8, usize);

const CLEAR_SLOTS_START: usize = 0xdb40;
const CLEAR_SLOTS_END: usize = 0x12180;
const CLEAR_SLOTS_COUNT: usize = (CLEAR_SLOTS_END - CLEAR_SLOTS_START) / 8; // 2,248 pointers
const _: () = assert!(CLEAR_SLOTS_COUNT.is_multiple_of(4));

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn clear_slots_avx2(ctx: *mut u8, release: ReleaseSlotFn) {
    use std::arch::x86_64::{__m256i, _mm256_loadu_si256, _mm256_testz_si256};

    let base_ptr = unsafe { ctx.add(CLEAR_SLOTS_START) as *mut usize };
    let mut i = 0usize;
    while i < CLEAR_SLOTS_COUNT {
        let p = unsafe { base_ptr.add(i) };
        let v = unsafe { _mm256_loadu_si256(p as *const __m256i) };
        if _mm256_testz_si256(v, v) == 0 {
            for k in 0..4 {
                let slot_ptr = unsafe { p.add(k) };
                let val = unsafe { slot_ptr.read() };
                if val != 0 {
                    unsafe {
                        release(ctx, val);
                        slot_ptr.write(0);
                    }
                }
            }
        }
        i += 4;
    }
}

unsafe fn clear_slots_scalar(ctx: *mut u8, release: ReleaseSlotFn) {
    let base_ptr = unsafe { ctx.add(CLEAR_SLOTS_START) as *mut usize };
    for i in 0..CLEAR_SLOTS_COUNT {
        let slot_ptr = unsafe { base_ptr.add(i) };
        let val = unsafe { slot_ptr.read() };
        if val != 0 {
            unsafe {
                release(ctx, val);
                slot_ptr.write(0);
            }
        }
    }
}

pub(crate) extern "win64" fn recomp_clear_bound_descriptor_slots(ctx: *mut u8) {
    let base = IMAGE_BASE.load(Relaxed);
    // SAFETY: matches `+0x4da9ec0` exactly.
    unsafe {
        let pre: ClearPreFn = std::mem::transmute(base + CLEAR_SLOTS_PRE_RVA);
        pre(ctx);
        let release: ReleaseSlotFn = std::mem::transmute(base + RELEASE_BOUND_SLOT_RVA);
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            clear_slots_avx2(ctx, release);
            return;
        }
        clear_slots_scalar(ctx, release);
    }
}

// ---------------------------------------------------------------------------
// 2. `vic_IndirectDrawDispatch` (`+0x4e33e10`) &
//    `vic_IndirectDrawOffset` (`+0x555e800`) — hot render-thread ExecuteIndirect
//    frontends (#5 & #11 on render threads).

type DirtyCbFn = unsafe extern "win64" fn(*mut u8, u64, usize);
type FlushStateFn = unsafe extern "win64" fn(*mut u8, u64);
type ExecuteIndirectVtableFn =
    unsafe extern "win64" fn(*mut u8, *const u8, u32, usize, u64, usize, u64);

const DIRTY_MASK_LO: u64 = 0x0000_03ff_fffd_ffff;
const DIRTY_MASK_HI: u64 = 0x0000_0372_0002_f0ff;
const DIRTY_TABLE_BITS: u64 = 0x0000_0070_0000_f0ff;

/// Shared state-flush prefix for `+0x4e33e10` and `+0x555e800`.
/// Replaces both `LOCK CMPXCHG` retry loops (`+0x4000000` / `-0x4000000`) with
/// single `fetch_add` / `fetch_sub` (`LOCK XADD`) instructions.
#[inline(always)]
unsafe fn indirect_draw_flush_prefix(ctx: *mut u8, base: usize) -> *mut u8 {
    // SAFETY: offsets verified directly against `+0x4e33e10` and `+0x555e800`.
    unsafe {
        let ring_ctx = ctx.add(0x12780);
        let mut cmd_list = *(ctx.add(0x127c8) as *const *mut u8);
        if cmd_list.is_null() {
            let ensure: VoidCtxFn = std::mem::transmute(base + GFX_ENSURE_CMDLIST_RVA);
            ensure(ring_ctx);
            cmd_list = *(ctx.add(0x127c8) as *const *mut u8);
        }

        let d0 = *(ctx.add(0x20) as *const u64);
        let cur_lo = *(ctx.add(0x12520) as *const u64);
        let cur_hi = *(ctx.add(0x12528) as *const u64);
        let merged_lo = (d0 & DIRTY_MASK_LO) | cur_lo;
        let merged_hi = (d0 & DIRTY_MASK_HI) | cur_hi;
        (ctx.add(0x12520) as *mut u64).write(merged_lo);
        (ctx.add(0x12528) as *mut u64).write(merged_hi);
        (ctx.add(0x20) as *mut u64).write(0);

        let mut flush_bits = merged_lo;
        if (merged_lo & 0x0000_0300_0000_0000) != 0 {
            let cb_addr = *(ctx.add(0x122c0) as *const usize);
            if cb_addr != 0 {
                let ref_atomic = &*(*(ctx.add(0x12198) as *const *const AtomicU32));
                ref_atomic.fetch_add(0x0400_0000, AcqRel);
                let cb: DirtyCbFn = std::mem::transmute(cb_addr);
                let user = *(ctx.add(0x122c8) as *const usize);
                cb(ctx, merged_lo, user);
                ref_atomic.fetch_sub(0x0400_0000, AcqRel);
                flush_bits = *(ctx.add(0x12520) as *const u64);
            }
        }

        if (flush_bits & !DIRTY_TABLE_BITS) != 0 {
            let d1 = *(ctx.add(0x20) as *const u64);
            (ctx.add(0x20) as *mut u64).write(0);
            let p_hi = ctx.add(0x12528) as *mut u64;
            p_hi.write(p_hi.read() | d1);
            (ctx.add(0x12520) as *mut u64).write(0);
            let full_flush: FlushStateFn = std::mem::transmute(base + FLUSH_STATE_FULL_RVA);
            full_flush(ctx, flush_bits | d1);
        } else if flush_bits != 0 {
            let d1 = *(ctx.add(0x20) as *const u64);
            (ctx.add(0x20) as *mut u64).write(0);
            let p_hi = ctx.add(0x12528) as *mut u64;
            p_hi.write(p_hi.read() | d1);
            (ctx.add(0x12520) as *mut u64).write(0);
            let light_flush: FlushStateFn = std::mem::transmute(base + FLUSH_STATE_LIGHT_RVA);
            light_flush(ctx, flush_bits | d1);
        }

        if (merged_lo & DIRTY_TABLE_BITS) != 0 {
            let p_hi = ctx.add(0x12528) as *mut u64;
            p_hi.write(p_hi.read() | DIRTY_TABLE_BITS);
        }

        *ctx.add(0x121a4) = 1;
        let pre_bind: VoidCtxFn = std::mem::transmute(base + GFX_PRE_BIND_RVA);
        pre_bind(ring_ctx);
        cmd_list
    }
}

/// Replacement for `FUN_144e33e10` (`+0x4e33e10`).
pub(crate) extern "win64" fn recomp_indirect_draw_dispatch(ctx: *mut u8, arg_obj: *const u8, extra_off: u32) {
    let base = IMAGE_BASE.load(Relaxed);
    // SAFETY: verified against `+0x4e33e10` lines `144e33f4d..144e33ffc`.
    unsafe {
        let cmd_list = indirect_draw_flush_prefix(ctx, base);
        if *(ctx.add(0x32148) as *const usize) != 0 {
            let arg_buf = *(arg_obj.add(0x20) as *const usize);
            let flags = *(arg_obj.add(0x10) as *const u16);
            let base_off = if (flags & 0x2040) != 0 {
                *(arg_obj.add(0x14) as *const u32)
            } else {
                0
            };
            let arg_offset = base_off.wrapping_add(extra_off) as u64;
            let cmd_sig = *((base + INDIRECT_CMD_SIG_RVA) as *const *const u8);
            let vt = *(cmd_list as *const *const usize);
            let exec_ind: ExecuteIndirectVtableFn = std::mem::transmute(*vt.add(0x1e8 / 8));
            exec_ind(cmd_list, cmd_sig, 1, arg_buf, arg_offset, 0, 0);
        }
    }
}

/// Replacement for `FUN_14555e800` (`+0x555e800`).
pub(crate) extern "win64" fn recomp_indirect_draw_offset(ctx: *mut u8, ptr: u64) {
    let base = IMAGE_BASE.load(Relaxed);
    // SAFETY: verified against `+0x555e800` lines `14555e93c..14555e97c`.
    unsafe {
        let cmd_list = indirect_draw_flush_prefix(ctx, base);
        if *(ctx.add(0x32148) as *const usize) != 0 {
            let heap_base = *((base + HEAP_BASE_PTR_RVA) as *const u64);
            let arg_offset = ptr.wrapping_sub(heap_base);
            let arg_buf = *((base + INDIRECT_ARG_BUF_RVA) as *const usize);
            let cmd_sig = *((base + INDIRECT_CMD_SIG_RVA) as *const *const u8);
            let vt = *(cmd_list as *const *const usize);
            let exec_ind: ExecuteIndirectVtableFn = std::mem::transmute(*vt.add(0x1e8 / 8));
            exec_ind(cmd_list, cmd_sig, 1, arg_buf, arg_offset, 0, 0);
        }
    }
}

// ---------------------------------------------------------------------------
// Installation.

#[cfg(windows)]
pub(crate) unsafe fn apply(base: usize, size: usize, pool: &mut super::DetourPool) -> usize {
    IMAGE_BASE.store(base, Relaxed);

    let targets = [
        FunctionTarget {
            name: "vic_ClearBoundDescriptorSlots",
            offset: CLEAR_BOUND_SLOTS_RVA,
            prologue: CLEAR_BOUND_SLOTS_PROLOGUE,
            replacement: recomp_clear_bound_descriptor_slots as *const () as usize,
        },
        FunctionTarget {
            name: "vic_IndirectDrawDispatch",
            offset: INDIRECT_DRAW_DISPATCH_RVA,
            prologue: INDIRECT_DRAW_DISPATCH_PROLOGUE,
            replacement: recomp_indirect_draw_dispatch as *const () as usize,
        },
        FunctionTarget {
            name: "vic_IndirectDrawOffset",
            offset: INDIRECT_DRAW_OFFSET_RVA,
            prologue: INDIRECT_DRAW_OFFSET_PROLOGUE,
            replacement: recomp_indirect_draw_offset as *const () as usize,
        },
    ];

    let mut replaced = 0usize;
    for t in &targets {
        let status = unsafe { super::install_detour(base, size, pool, t) };
        match status {
            RecompStatus::Done => {
                replaced += 1;
                tracing::info!(
                    func = t.name,
                    offset = format_args!("{:#x}", t.offset),
                    "surgical recomp [render]: replaced"
                );
            }
            RecompStatus::Differs => {
                tracing::warn!(
                    func = t.name,
                    offset = format_args!("{:#x}", t.offset),
                    "surgical recomp [render]: prologue differs, skipped"
                );
            }
            RecompStatus::Failed(why) => {
                tracing::warn!(
                    func = t.name,
                    offset = format_args!("{:#x}", t.offset),
                    why,
                    "surgical recomp [render]: detour install failed"
                );
            }
        }
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static RELEASED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

    unsafe extern "win64" fn record_release(_ctx: *mut u8, val: usize) {
        RELEASED.lock().unwrap().push(val);
    }

    #[test]
    fn clear_slots_avx2_and_scalar_preserve_exact_order_and_zero_all() {
        let mut ctx_words = vec![0u64; (CLEAR_SLOTS_END + 64) / 8];
        let ctx = ctx_words.as_mut_ptr() as *mut u8;
        let base_ptr = unsafe { ctx.add(CLEAR_SLOTS_START) as *mut usize };
        let indices = [0usize, 3, 4, 17, 407, 408, 1025, CLEAR_SLOTS_COUNT - 1];
        for (k, &idx) in indices.iter().enumerate() {
            unsafe { base_ptr.add(idx).write(0x1000 + k) };
        }

        RELEASED.lock().unwrap().clear();
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            unsafe { clear_slots_avx2(ctx, record_release) };
        } else {
            unsafe { clear_slots_scalar(ctx, record_release) };
        }

        let got = RELEASED.lock().unwrap().clone();
        let expected: Vec<usize> = (0..indices.len()).map(|k| 0x1000 + k).collect();
        assert_eq!(got, expected);
        for i in 0..CLEAR_SLOTS_COUNT {
            assert_eq!(unsafe { base_ptr.add(i).read() }, 0);
        }
    }
}
