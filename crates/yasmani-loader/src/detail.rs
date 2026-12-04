//! The title's world level-of-detail scale, set at load and held
//! (`YASMANI_LOD_SCALE=<s>`, 0.3 to 1.0; unset: the title's own).
//!
//! Ported from ReVIctory (ReTerryDavis, GPL-3.0), as of its commit ee24708
//! (`crates/victory-loader/src/detail.rs`, `VICTORY_LOD_SCALE`; its
//! `VICTORY_SMALL_CULL` and `VICTORY_VEHICLE_LOD_BIAS` are not brought over).
//! Measured with the same global in butucas-build (`VICTORY_LOD_SCALE=0.5`,
//! RTX 4070 SUPER): -2.95 ms a frame at the median, -7.6 ms at the 95th
//! percentile; not measured here yet.
//!
//! The title reads the scale from its own settings (`settings.xml` in its
//! storage, `advancedGraphics`: `lodScale`), and the same value can be set
//! there with no code at all (with the title closed). This switch does it
//! without touching the title's files: the place in
//! `CSettingsManager::ApplySettings` (+0x22434a0, game_scarlett_master.exe
//! 1.0.2.1) that copies the value from the live settings into the global the
//! engine reads (+0xa15e200) is made to store the value asked for instead. It
//! is compared byte for byte first and left alone, said so, if it differs.
//!
//! The title does not leave the scale there: something stores 1.0 into it
//! later (its LOD start-up, +0x1df5040, does; seen once, some 40 s into a
//! run), while the distance made of it stays. So [`apply_asked`] also keeps
//! the global and the distance at what was asked for the rest of the run
//! ([`hold`]).
//!
//! What the picture loses: `lodScale` sets the distance to which the detailed
//! models are drawn, `clamp(lodScale, 0, 1) * 950 + 50` metres (1.0 is
//! 1,000 m; 0.5 is 525 m), so lower-detail models and their pop come nearer.

/// The global the engine reads the world LOD scale from; written by
/// [`LOD_SCALE`], then turned into a distance (`clamp(s, 0, 1) * 950 + 50`
/// into +0x6b520b0) by the call that follows it (+0x5edebc0), from `xmm0`.
pub const LOD_SCALE_GLOBAL: usize = 0xa15e200;
/// The distance detailed models reach, in metres, made of it ([`LOD_SCALE`]).
pub const LOD_METRES_GLOBAL: usize = 0x6b520b0;

/// A place in the title's code: its image offset, what it is, and the bytes
/// it holds in the build it was found in.
pub struct Site {
    pub at: usize,
    pub what: &'static str,
    pub bytes: &'static [u8],
}

/// +0x224360a: `vmovss xmm0, [rsi+0xd4]` (the settings' `lodScale`) ;
/// `vmovss [+0xa15e200], xmm0`.
pub const LOD_SCALE: Site = Site {
    at: 0x224360a,
    what: "world LOD scale",
    bytes: &[
        0xc5, 0xfa, 0x10, 0x86, 0xd4, 0x00, 0x00, 0x00, // vmovss xmm0, [rsi+0xd4]
        0xc5, 0xfa, 0x11, 0x05, 0xe6, 0xab, 0xf1, 0x07, // vmovss [rip+0x7f1abe6], xmm0
    ],
};

/// The range `YASMANI_LOD_SCALE` takes.
pub const RANGE: std::ops::RangeInclusive<f32> = 0.3..=1.0;

/// `rel32` from the end of an instruction at image offset `next` to `to`.
fn rel(to: usize, next: usize) -> [u8; 4] {
    ((to as i64 - next as i64) as i32).to_le_bytes()
}

/// What goes at [`LOD_SCALE`] (16 bytes): `mov eax, scale ; mov
/// [+0xa15e200], eax ; vmovd xmm0, eax ; nop`, so the call after it is
/// handed the same value in `xmm0`.
pub fn lod_scale_code(scale: f32) -> Vec<u8> {
    let mut c = vec![0xb8];
    c.extend(scale.to_bits().to_le_bytes());
    c.extend([0x89, 0x05]);
    c.extend(rel(LOD_SCALE_GLOBAL, LOD_SCALE.at + c.len() + 4));
    c.extend([0xc5, 0xf9, 0x6e, 0xc0, 0x90]);
    c
}

/// The distance in metres the title makes of `scale`.
pub fn metres(scale: f32) -> f32 {
    scale.clamp(0.0, 1.0) * 950.0 + 50.0
}

fn is_off(spec: &str) -> bool {
    let s = spec.trim();
    s.is_empty() || s == "0" || s.eq_ignore_ascii_case("off")
}

/// A number in [`RANGE`]; empty, `0` or `off` is `None` (the title's own
/// value), as is anything else.
pub fn parse(spec: &str) -> Option<f32> {
    if is_off(spec) {
        return None;
    }
    spec.trim().parse::<f32>().ok().filter(|v| v.is_finite() && RANGE.contains(v))
}

/// `YASMANI_LOD_SCALE=<s>`, 0.3 to 1.0 (e.g. 0.5); unset is `None`, and so
/// is a value out of range (said why).
pub fn asked_lod_scale() -> Option<f32> {
    let spec = std::env::var("YASMANI_LOD_SCALE").ok()?;
    let value = parse(&spec);
    if value.is_none() && !is_off(&spec) {
        eprintln!(
            "Yasmani: YASMANI_LOD_SCALE={spec}: expected {} to {}, or 0/off for the title's own; left as the title has it",
            RANGE.start(),
            RANGE.end()
        );
    }
    value
}

/// What became of the patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patched {
    Done,
    /// The bytes are not the ones expected: left alone.
    Differs,
    Failed(&'static str),
}

/// Writes `code` over `site` if the title's bytes there are `site.bytes`.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
#[cfg(windows)]
unsafe fn write(base: usize, size: usize, site: &Site, code: &[u8]) -> Patched {
    if code.len() > site.bytes.len() {
        return Patched::Failed("replacement longer than the bytes compared");
    }
    // SAFETY: the caller's promise.
    match unsafe { crate::detour::matches(base, size, site.at, site.bytes) } {
        Err(why) => return Patched::Failed(why),
        Ok(false) => return Patched::Differs,
        Ok(true) => {}
    }
    // SAFETY: inside the image (checked); nothing runs it yet.
    match unsafe { crate::detour::write_code(base + site.at, code) } {
        Ok(()) => Patched::Done,
        Err(why) => Patched::Failed(why),
    }
}

/// Keeps `held` (globals by their offsets, and their values) at those values:
/// looked at twice a second, put back if the title stored another, and said
/// the first times.
#[cfg(windows)]
fn hold(base: usize, held: Vec<(usize, f32)>) {
    let spawned = std::thread::Builder::new().name("yasmani-lod".into()).spawn(move || {
        let mut said = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            for &(offset, value) in &held {
                let at = (base + offset) as *mut u32;
                // SAFETY: an aligned global in the data of the title's
                // image, which stays mapped; the title reads and writes
                // it with plain 32-bit loads and stores as well.
                let was = f32::from_bits(unsafe { at.read_volatile() });
                if was == value {
                    continue;
                }
                // SAFETY: as above.
                unsafe { at.write_volatile(value.to_bits()) };
                if said < 16 {
                    said += 1;
                    tracing::info!(global = format_args!("{offset:#x}"), was, now = value, "detail: put back to what was asked");
                }
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "detail: no thread to keep the values asked for");
    }
}

/// Applies `YASMANI_LOD_SCALE` if it is set, and keeps it so ([`hold`]); a
/// line in the log and on standard output.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    let Some(scale) = asked_lod_scale() else {
        return;
    };
    let metres = metres(scale);
    // SAFETY: the caller's promise.
    let done = unsafe { write(base, size, &LOD_SCALE, &lod_scale_code(scale)) };
    let offset = format!("{:#x}", LOD_SCALE.at);
    match done {
        Patched::Done => {
            println!("YASMANI_LOD_SCALE={scale} is on: detailed models drawn to {metres:.0} m (the title's own 1,000 m), held there");
            tracing::info!(site = %offset, scale, metres, "detail: world LOD scale patched");
            hold(base, vec![(LOD_SCALE_GLOBAL, scale), (LOD_METRES_GLOBAL, metres)]);
        }
        Patched::Differs => {
            println!("YASMANI_LOD_SCALE: not applied, the title's bytes at +{offset} are not the ones expected (another build?)");
            tracing::warn!(site = %offset, "detail: not patched, the title's bytes there are not the ones expected (another build?)");
        }
        Patched::Failed(why) => {
            println!("YASMANI_LOD_SCALE: not applied ({why})");
            tracing::warn!(site = %offset, why, "detail: not patched");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the `rel32` ending at `end` of `code` placed at `at` points.
    fn target(at: usize, code: &[u8], end: usize) -> usize {
        (at as i64 + end as i64 + i64::from(i32::from_le_bytes(code[end - 4..end].try_into().unwrap()))) as usize
    }

    #[test]
    fn the_place_is_the_titles_read_of_its_setting() {
        assert_eq!(target(LOD_SCALE.at, LOD_SCALE.bytes, 16), LOD_SCALE_GLOBAL);
    }

    #[test]
    fn the_code_stores_the_value_where_the_title_did() {
        let lod = lod_scale_code(0.35);
        assert_eq!(lod.len(), LOD_SCALE.bytes.len());
        assert_eq!(lod[0], 0xb8);
        assert_eq!(f32::from_bits(u32::from_le_bytes(lod[1..5].try_into().unwrap())), 0.35);
        assert_eq!(lod[5..7], [0x89, 0x05]);
        assert_eq!(target(LOD_SCALE.at, &lod, 11), LOD_SCALE_GLOBAL);
        assert_eq!(lod[11..], [0xc5, 0xf9, 0x6e, 0xc0, 0x90], "vmovd xmm0, eax ; nop");
        assert_eq!(metres(0.5), 525.0);
        assert_eq!(metres(1.0), 1000.0);
    }

    #[test]
    fn the_switch_parses() {
        assert_eq!(parse("0.5"), Some(0.5));
        assert_eq!(parse(" 1 "), Some(1.0));
        assert_eq!(parse("0.3"), Some(0.3));
        assert_eq!(parse("0"), None);
        assert_eq!(parse("off"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("1.5"), None);
        assert_eq!(parse("0.29"), None);
        assert_eq!(parse("0.05"), None);
        assert_eq!(parse("nan"), None);
        assert_eq!(parse("-0.5"), None);
    }

    /// The bytes written over, and those of the title the patch is made in
    /// (`write`), in a fake image: done once, then left alone.
    #[cfg(windows)]
    #[test]
    fn the_patch_is_made_only_over_the_expected_bytes() {
        let size = LOD_SCALE.at + 0x100;
        let mut image = vec![0u8; size];
        image[LOD_SCALE.at..LOD_SCALE.at + 16].copy_from_slice(LOD_SCALE.bytes);
        let base = image.as_mut_ptr() as usize;
        let code = lod_scale_code(0.5);
        // SAFETY: our own buffer, which nothing runs.
        unsafe {
            assert_eq!(write(base, size, &LOD_SCALE, &code), Patched::Done);
            assert_eq!(write(base, size, &LOD_SCALE, &code), Patched::Differs);
            assert!(matches!(write(base, LOD_SCALE.at + 8, &LOD_SCALE, &code), Patched::Failed(_)));
        }
        assert_eq!(&image[LOD_SCALE.at..LOD_SCALE.at + 16], &code[..]);
    }
}
