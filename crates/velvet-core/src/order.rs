//! Fractional ordering keys over the charset `0-9A-Za-z` (byte order).

/// Returns a key strictly between `before` and `after` in byte order.
/// `None` means open-ended. Never panics: if `before >= after`, behaves as
/// `key_between(before, None)`.
pub fn key_between(before: Option<&str>, after: Option<&str>) -> String {
    let a = digits(before.unwrap_or(""));
    let b = after.map(digits);
    let b = match b {
        // Unusable upper bound (inverted, equal, or all zeros): open-ended.
        Some(b) if a >= b => None,
        other => other,
    };
    let mid = midpoint(&a, b.as_deref());
    mid.into_iter()
        .map(|d| ALPHABET[d as usize] as char)
        .collect()
}

const ALPHABET: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const BASE: u8 = 62;

/// Digit values with trailing zeros stripped (they carry no information).
/// Characters outside the charset count as zero.
fn digits(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s
        .bytes()
        .map(|c| ALPHABET.iter().position(|&a| a == c).unwrap_or(0) as u8)
        .collect();
    while v.last() == Some(&0) {
        v.pop();
    }
    v
}

/// Midpoint of fractions `a < b` (`b == None` is 1.0). Result ends in a
/// nonzero digit and is strictly between them. `a` has no trailing zeros.
fn midpoint(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    // Iterative: synced keys can be arbitrarily long.
    let (mut a, mut b) = (a, b);
    let mut out = Vec::new();
    loop {
        if let Some(bs) = b {
            let mut n = 0;
            while n < bs.len() && a.get(n).copied().unwrap_or(0) == bs[n] {
                n += 1;
            }
            if n > 0 {
                out.extend_from_slice(&bs[..n]);
                a = a.get(n..).unwrap_or(&[]);
                b = Some(&bs[n..]);
                continue;
            }
        }
        let da = a.first().copied().unwrap_or(0);
        // `b` is never empty here (`a < b` is an invariant), but a synced key
        // must not be able to panic this, so no direct index and no u8 subtraction.
        let db = b.and_then(|b| b.first().copied()).unwrap_or(BASE);
        if db > da.saturating_add(1) {
            out.push((da + db) / 2);
            return out;
        }
        match b {
            Some(bs) if bs.len() > 1 => {
                out.push(bs[0]);
                return out;
            }
            _ => {
                out.push(da);
                a = a.get(1..).unwrap_or(&[]);
                b = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn key_between_properties(positions in proptest::collection::vec(0usize..10_000, 1000)) {
            let mut keys: Vec<String> = Vec::new();
            for p in positions {
                let i = p % (keys.len() + 1);
                let before = if i == 0 { None } else { Some(keys[i - 1].as_str()) };
                let after = keys.get(i).map(|s| s.as_str());
                let k = key_between(before, after);
                prop_assert!(!k.is_empty());
                prop_assert!(!k.ends_with('0'));
                prop_assert!(k.bytes().all(|c| c.is_ascii_alphanumeric()));
                keys.insert(i, k);
            }
            for w in keys.windows(2) {
                prop_assert!(w[0] < w[1], "{} !< {}", w[0], w[1]);
            }
        }
    }

    #[test]
    fn repeated_before_first_works() {
        let mut first = key_between(None, None);
        for _ in 0..200 {
            let k = key_between(None, Some(&first));
            assert!(k < first && !k.is_empty() && !k.ends_with('0'));
            first = k;
        }
    }

    #[test]
    fn repeated_after_last_works() {
        let mut last = key_between(None, None);
        for _ in 0..200 {
            let k = key_between(Some(&last), None);
            assert!(k > last && !k.ends_with('0'));
            last = k;
        }
    }

    #[test]
    fn inverted_arguments_do_not_panic() {
        let k = key_between(Some("b"), Some("a"));
        assert!(k.as_str() > "b");
        let k = key_between(Some("b"), Some("b"));
        assert!(k.as_str() > "b");
        let _ = key_between(None, Some("0"));
        let _ = key_between(Some("!!"), Some("é"));
    }

    #[test]
    fn midpoint_long_keys_no_stack_overflow() {
        let a = "a".repeat(100_000);
        let b = a.clone() + "b";
        let k = key_between(Some(&a), Some(&b));
        assert!(a < k && k < b);
        let z = "z".repeat(100_000);
        let k = key_between(Some(&z), None);
        assert!(k > z);
    }

    #[test]
    fn midpoint_handles_adversarial_synced_keys() {
        let keys = ["", "\u{0}", "0", "00", "z", "zz", "a", "ab", "!!", "é"];
        for a in keys {
            for b in keys {
                let k = key_between(Some(a), Some(b));
                assert!(!k.is_empty() && !k.ends_with('0'), "{a:?} {b:?} -> {k:?}");
            }
            assert!(!key_between(Some(a), None).is_empty());
            assert!(!key_between(None, Some(a)).is_empty());
        }
    }

    #[test]
    fn empty_equal_reversed_and_non_ascii_bounds_never_panic() {
        // An empty upper bound is "nothing above zero", so it behaves as open-ended.
        for b in [Some(""), Some("0"), Some("000")] {
            let k = key_between(Some("a"), b);
            assert!(k.as_str() > "a" && !k.ends_with('0'), "{b:?} -> {k:?}");
            let k = key_between(None, b);
            assert!(!k.is_empty() && !k.ends_with('0'), "{b:?} -> {k:?}");
        }
        // Equal and reversed bounds.
        assert!(key_between(Some("m"), Some("m")).as_str() > "m");
        assert!(key_between(Some("z"), Some("a")).as_str() > "z");
        // The next char of `b` is lower than `a`'s (after a common prefix).
        assert!(key_between(Some("ab"), Some("aa")).as_str() > "ab");
        // Non-ASCII counts as zero digits and never panics.
        for (a, b) in [
            ("é", "é"),
            ("é", "a"),
            ("a", "é"),
            ("日本", "日本語"),
            ("\u{0}", ""),
        ] {
            let _ = key_between(Some(a), Some(b));
            let _ = key_between(Some(b), Some(a));
        }
    }

    #[test]
    fn exhaustive_short_keys_are_strictly_between_or_after() {
        let alphabet = ["0", "1", "A", "y", "z", "!", "é"];
        let mut keys = vec![String::new()];
        for _ in 0..3 {
            let next: Vec<String> = keys
                .iter()
                .flat_map(|k| alphabet.iter().map(move |c| format!("{k}{c}")))
                .collect();
            keys.extend(next);
        }
        let valid = |k: &str| k.bytes().all(|c| c.is_ascii_alphanumeric());
        for a in keys.iter().map(String::as_str).map(Some).chain([None]) {
            for b in keys.iter().map(String::as_str).map(Some).chain([None]) {
                let k = key_between(a, b);
                assert!(!k.is_empty() && !k.ends_with('0'), "{a:?} {b:?} -> {k:?}");
                assert!(k.bytes().all(|c| c.is_ascii_alphanumeric()));
                // For well-formed bounds with a < b the key is strictly between.
                let ta = a.unwrap_or("").trim_end_matches('0');
                if let Some(b) = b
                    && valid(ta)
                    && valid(b)
                    && ta < b.trim_end_matches('0')
                {
                    let tb = b.trim_end_matches('0');
                    assert!(ta < k.as_str() && k.as_str() < tb, "{a:?} {b:?} -> {k:?}");
                }
            }
        }
    }
}
