//! Read-only access to two well-known string values. The registry is never
//! written, and callers pass constant keys, never anything from the frontend.

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

use super::wide::{from_wide, to_wide};

/// Reads a `REG_SZ` value from `HKEY_LOCAL_MACHINE`. `None` if missing,
/// unreadable or longer than the buffer.
pub fn read_local_machine_string(subkey: &str, value: &str) -> Option<String> {
    const CAPACITY: usize = 256;
    let subkey = to_wide(subkey);
    let value = to_wide(value);
    let mut buffer = [0u16; CAPACITY];
    let mut size_bytes = (CAPACITY * size_of::<u16>()) as u32;

    // SAFETY: `subkey` and `value` are NUL-terminated UTF-16 buffers that outlive the call;
    // `buffer` is writable for `size_bytes` bytes; `RRF_RT_REG_SZ` restricts the type to
    // strings; the optional `pdwtype` pointer may be null.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size_bytes,
        )
    };

    (status == ERROR_SUCCESS).then(|| from_wide(&buffer))
}
