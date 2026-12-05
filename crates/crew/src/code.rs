//! Random ids and the security code two people compare when they pair.

use sha2::{Digest, Sha256};

/// `n` random bytes as lowercase hex.
pub fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).expect("the system random source failed");
    hex::encode(b)
}

/// The code both screens show after pairing: 16 digits in four groups, e.g. `4821 0937 5512 8830`.
///
/// It is computed from both machines' public keys (order does not matter) and the invite's secret.
/// Someone who intercepted the invite and sat in the middle would hold different keys on each side,
/// so the two screens would show different codes. 16 digits (about 53 bits) keeps it out of reach
/// of grinding keys until the codes happen to match.
pub fn security_code(a: &[u8; 32], b: &[u8; 32], invite_secret: &str) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let mut h = Sha256::new();
    h.update(b"hangar-crew security code v1\0");
    h.update(lo);
    h.update(hi);
    h.update(invite_secret.as_bytes());
    let d = h.finalize();
    let n = u64::from_be_bytes(d[..8].try_into().unwrap()) % 10_000_000_000_000_000;
    let s = format!("{n:016}");
    format!("{} {} {} {}", &s[0..4], &s[4..8], &s[8..12], &s[12..16])
}

/// Compares two secrets without stopping at the first difference.
pub fn same_secret(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_is_the_same_from_both_sides() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        assert_eq!(security_code(&a, &b, "s"), security_code(&b, &a, "s"));
    }

    #[test]
    fn the_code_changes_with_any_input() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        let c = [3u8; 32];
        let base = security_code(&a, &b, "s");
        assert_ne!(base, security_code(&a, &c, "s"));
        assert_ne!(base, security_code(&a, &b, "t"));
        assert_eq!(base.len(), 19);
        assert!(base.split(' ').all(|g| g.len() == 4 && g.chars().all(|c| c.is_ascii_digit())));
    }

    #[test]
    fn secrets_compare_exactly() {
        assert!(same_secret("abc", "abc"));
        assert!(!same_secret("abc", "abd"));
        assert!(!same_secret("abc", "abcd"));
    }
}
