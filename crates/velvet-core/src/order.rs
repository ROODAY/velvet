//! Fractional ordering keys over the charset `0-9A-Za-z` (byte order).

/// Returns a key strictly between `before` and `after` in byte order.
/// `None` means open-ended. Never panics: if `before >= after`, behaves as
/// `key_between(before, None)`.
///
/// At either end of a sequence the key is one small step from its neighbour,
/// not halfway to the end, so adding there again and again keeps keys short.
pub fn key_between(before: Option<&str>, after: Option<&str>) -> String {
    let a = digits(before.unwrap_or(""));
    let b = after.map(digits);
    let b = match b {
        // Unusable upper bound (inverted, equal, or all zeros): open-ended.
        Some(b) if a >= b => None,
        other => other,
    };
    // Outside the charset a digit isn't the character's place in byte order, so
    // one step might not get past it.
    let plain = |s: Option<&str>| s.is_some_and(|s| s.bytes().all(|c| c.is_ascii_alphanumeric()));
    let key = match &b {
        None if !a.is_empty() && plain(before) => step(&a, true),
        Some(b) if a.is_empty() && plain(after) => step(b, false),
        _ => midpoint(&a, b.as_deref()),
    };
    key.into_iter()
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

/// How many digits a step at an end counts in.
const STEP_DIGITS: usize = 3;

/// The key one step after `key` (`up`) or before it. `key` is not empty and has
/// no trailing zeros.
///
/// Leading digits that are already at that end (`z` going up, `0` going down)
/// have no room left, so the step counts in the [`STEP_DIGITS`] digits after
/// them. The key gets one character longer only when those run out, after
/// 61 * 62^2 steps, also when `key` is long already.
fn step(key: &[u8], up: bool) -> Vec<u8> {
    let (end, wrapped) = if up { (BASE - 1, 0) } else { (0, BASE - 1) };
    let full = key.iter().take_while(|&&d| d == end).count();
    let mut out: Vec<u8> = key.iter().copied().take(full + STEP_DIGITS).collect();
    out.resize(full + STEP_DIGITS, 0);
    // The digit after the full ones isn't at the end, so the carry stops there.
    for d in out.iter_mut().rev() {
        if *d != end {
            *d = if up { *d + 1 } else { *d - 1 };
            break;
        }
        *d = wrapped;
    }
    while out.last() == Some(&0) {
        out.pop();
    }
    out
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

    /// `key_between` as released up to 0.14.0, which halves at the ends too.
    /// Those versions share lists with this one.
    mod released {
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

        const ALPHABET: &[u8; 62] =
            b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        const BASE: u8 = 62;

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
    }

    type KeyFn = fn(Option<&str>, Option<&str>) -> String;

    /// The key next to `from` at the top or bottom end, after `n` adds there.
    /// Checks the order and the form of each.
    fn grow(mut from: String, n: usize, top: bool, key: impl Fn(usize) -> KeyFn) -> String {
        for i in 0..n {
            let k = if top {
                key(i)(None, Some(&from))
            } else {
                key(i)(Some(&from), None)
            };
            assert!(if top { k < from } else { k > from }, "{from} -> {k}");
            assert!(!k.ends_with('0') && k.bytes().all(|c| c.is_ascii_alphanumeric()));
            from = k;
        }
        from
    }

    #[test]
    fn keys_at_the_ends_stay_short() {
        for top in [true, false] {
            let last = grow("V".into(), 100_000, top, |_| key_between);
            assert!(last.len() <= STEP_DIGITS, "{top} {last}");
        }
    }

    #[test]
    fn long_existing_keys_hardly_grow() {
        for top in [true, false] {
            for n in [20, 100, 1_000, 5_000] {
                let long = grow("V".into(), n, top, |_| released::key_between);
                let last = grow(long.clone(), 2_000, top, |_| key_between);
                assert!(last.len() <= long.len() + STEP_DIGITS, "{top} {n}: {last}");
            }
        }
    }

    #[test]
    fn released_versions_and_this_one_extend_the_same_list() {
        for top in [true, false] {
            // Taking turns: only the released version's adds make keys longer.
            let alone = grow("V".into(), 500, top, |_| released::key_between);
            let mixed = grow("V".into(), 1_000, top, |i| {
                if i % 2 == 0 {
                    key_between
                } else {
                    released::key_between
                }
            });
            assert!(mixed.len() <= alone.len() + STEP_DIGITS, "{top} {mixed}");
            // Between two of the new keys both find the same one.
            let a = grow("V".into(), 50, top, |_| key_between);
            let b = grow(a.clone(), 1, top, |_| key_between);
            let (lo, hi) = if top { (&b, &a) } else { (&a, &b) };
            let k = released::key_between(Some(lo), Some(hi));
            assert!(*lo < k && k < *hi);
            assert_eq!(k, key_between(Some(lo), Some(hi)));
        }
    }

    #[test]
    fn a_step_carries_and_goes_deeper_when_the_digits_run_out() {
        for (from, up, down) in [
            ("V", "V01", "Uzz"),
            ("Vzz", "W", "Vzy"),
            ("1", "101", "0zz"),
            ("001", "002", "000zz"),
            ("yzz", "z", "yzy"),
            ("z", "z001", "yzz"),
            ("zzz", "zzz001", "zzy"),
            ("abcdef", "abd", "abb"),
        ] {
            assert_eq!(key_between(Some(from), None), up, "{from}");
            assert_eq!(key_between(None, Some(from)), down, "{from}");
        }
    }

    #[test]
    fn equal_and_reversed_neighbours_are_open_ended() {
        for (a, b) in [("V", "V"), ("V", "1"), ("0001", "0001"), ("zz", "z")] {
            assert_eq!(key_between(Some(a), Some(b)), key_between(Some(a), None));
        }
    }

    #[test]
    fn neighbours_outside_the_charset_get_the_released_key() {
        for odd in ["a~", "a\u{e9}", "a_b", "!", "\u{e9}", "0-1"] {
            for (a, b) in [(Some(odd), None), (None, Some(odd))] {
                assert_eq!(key_between(a, b), released::key_between(a, b), "{odd}");
            }
        }
    }
}
