//! What memory and disassembly need on the wire: base64 (`readMemory`'s
//! `data`, `writeMemory`'s) and addresses (the protocol's memory
//! references are strings; lldb-dap's are `0x`-prefixed hex addresses, so
//! an address the app computes, `reference + offset`, is one too).

/// An address as the protocol writes it: `0x`-prefixed hex, else decimal
/// (DAP's rule for `readMemory`'s `address`).
pub fn parse_address(s: &str) -> Option<u64> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

/// An address as a memory reference lldb-dap takes.
pub fn reference(address: u64) -> String {
    format!("0x{address:X}")
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64, padding optional, whitespace ignored; `None` on any
/// other character.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_both_ways() {
        for (raw, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (&[0xff, 0x00, 0x7f, 0x80][..], "/wB/gA=="),
        ] {
            assert_eq!(base64_encode(raw), text);
            assert_eq!(base64_decode(text).unwrap(), raw);
        }
        // lldb-dap's answer for `total` (14, then the next 4 bytes).
        assert_eq!(
            base64_decode("DgAAAAAgAAA=").unwrap(),
            vec![14, 0, 0, 0, 0, 0x20, 0, 0]
        );
        assert_eq!(base64_decode("Zm9v\nYg").unwrap(), b"foob");
        assert_eq!(base64_decode("Zm9v!"), None);
    }

    #[test]
    fn addresses() {
        assert_eq!(parse_address("0x7FFFFFFF71BC"), Some(0x7fff_ffff_71bc));
        assert_eq!(parse_address("4096"), Some(4096));
        assert_eq!(parse_address("0xzz"), None);
        assert_eq!(reference(0x7fff_ffff_71bc), "0x7FFFFFFF71BC");
    }
}
