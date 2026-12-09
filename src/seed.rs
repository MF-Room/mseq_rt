//! The seed as `MSEQ_SEED` gives it, on both platforms: the board's build option, and the desktop's
//! environment variable.

/// `0x` then hexadecimal digits, as the logs show a seed, or decimal digits, with `_` allowed
/// between them. `None` if `text` is not that, or does not fit in 64 bits.
pub(crate) const fn parse(text: &[u8]) -> Option<u64> {
    let (radix, mut i) = match text {
        [b'0', b'x' | b'X', ..] => (16, 2),
        _ => (10, 0),
    };
    let mut value: u64 = 0;
    let mut digits = 0;
    while i < text.len() {
        let digit = match text[i] {
            b'_' => {
                i += 1;
                continue;
            }
            byte @ b'0'..=b'9' => byte - b'0',
            byte @ b'a'..=b'f' if radix == 16 => byte - b'a' + 10,
            byte @ b'A'..=b'F' if radix == 16 => byte - b'A' + 10,
            _ => return None,
        };
        value = match value.checked_mul(radix) {
            Some(value) => value,
            None => return None,
        };
        value = match value.checked_add(digit as u64) {
            Some(value) => value,
            None => return None,
        };
        digits += 1;
        i += 1;
    }
    if digits == 0 { None } else { Some(value) }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn hexadecimal_as_logged() {
        assert_eq!(parse(b"0x3f2f1f378efb0057"), Some(0x3f2f_1f37_8efb_0057));
        assert_eq!(parse(b"0x000000000000002a"), Some(42));
        assert_eq!(parse(b"0XFFFF_FFFF_FFFF_FFFF"), Some(u64::MAX));
    }

    #[test]
    fn decimal() {
        assert_eq!(parse(b"42"), Some(42));
        assert_eq!(parse(b"18446744073709551615"), Some(u64::MAX));
    }

    #[test]
    fn not_a_seed() {
        for text in ["", "0x", "_", "0x_", "-1", "0xg", "1a", "0b101", " 42"] {
            assert_eq!(parse(text.as_bytes()), None, "{text:?}");
        }
        assert_eq!(parse(b"18446744073709551616"), None);
        assert_eq!(parse(b"0x1_0000_0000_0000_0000"), None);
    }
}
