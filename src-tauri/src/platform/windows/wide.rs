//! UTF-16 helpers for the Win32 "W" APIs.

/// NUL-terminated UTF-16 copy of `text`.
pub fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Text up to the first NUL (or the whole buffer when there is none).
pub fn from_wide(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_text_and_stops_at_the_terminator() {
        let wide = to_wide("Café ñ");
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(from_wide(&wide), "Café ñ");

        let mut padded = to_wide("C:");
        padded.extend([u16::from(b'x'); 4]);
        assert_eq!(from_wide(&padded), "C:");
    }

    #[test]
    fn handles_buffers_without_terminator_and_empty_buffers() {
        assert_eq!(from_wide(&[b'a'.into(), b'b'.into()]), "ab");
        assert_eq!(from_wide(&[]), "");
        assert_eq!(from_wide(&[0, 65]), "");
    }
}
