//! What code outside the loader needs to replace a function of the title
//! whole (`yasmani-recomp`, the surgical recompilation): memory for code
//! within `jmp rel32` reach of the image, the jump itself, a check of the
//! title's bytes and the write over them, and where the title's
//! thread-local block is (its static TLS index, see `crate::tls`).

pub use crate::console_insn::{STUBS_LEN, jump, near};
pub use crate::tls::image_tls_index;

/// Writes `code` at `at` (title code, made writable for it and put back).
///
/// # Safety
/// `at..at + code.len()` is mapped code no thread runs yet.
pub unsafe fn write_code(at: usize, code: &[u8]) -> Result<(), &'static str> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut old = 0;
    // SAFETY: as the caller says.
    unsafe {
        if VirtualProtect(at as *const _, code.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("Windows would not make it writable");
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
        let mut ignored = 0;
        VirtualProtect(at as *const _, code.len(), old, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, code.len());
    }
    Ok(())
}

/// Whether the title's bytes at `offset` of the image are `bytes`.
///
/// # Safety
/// The image of `size` bytes at `base` is mapped.
pub unsafe fn matches(base: usize, size: usize, offset: usize, bytes: &[u8]) -> Result<bool, &'static str> {
    if offset.checked_add(bytes.len()).is_none_or(|end| end > size) {
        return Err("outside the image");
    }
    // SAFETY: inside the mapped image (checked above).
    Ok(unsafe { std::slice::from_raw_parts((base + offset) as *const u8, bytes.len()) } == bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_checks_bounds_and_bytes() {
        let image = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let base = image.as_ptr() as usize;
        // SAFETY: `image` is mapped for its 8 bytes.
        unsafe {
            assert_eq!(matches(base, 8, 2, &[3, 4, 5]), Ok(true));
            assert_eq!(matches(base, 8, 2, &[3, 4, 6]), Ok(false));
            assert!(matches(base, 8, 6, &[7, 8, 9]).is_err());
        }
    }

    #[test]
    fn jump_reaches_forward_and_back() {
        assert_eq!(jump(0x1000, 0x1005), Some([0xe9, 0, 0, 0, 0]));
        assert_eq!(jump(0x1000, 0x1000), Some([0xe9, 0xfb, 0xff, 0xff, 0xff]));
        assert_eq!(jump(0x1_0000_0000, 0x10), None);
    }
}
