//! Password strength. [`check`] uses `zxcvbn` (feature `strength`, on with
//! `native`); the [`Strength`] type is always there.

/// How guessable a password is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct Strength {
    /// 0 (guessed at once) to 4 (very hard to guess).
    pub score: u8,
    /// Why it is weak, when it is.
    pub warning: Option<String>,
    /// What would make it stronger.
    pub suggestions: Vec<String>,
}

/// The strength of `password`. `inputs` are words the password shouldn't
/// lean on: the account's email and its local part.
#[cfg(feature = "strength")]
pub fn check(password: &str, inputs: &[&str]) -> Strength {
    let e = zxcvbn::zxcvbn(password, inputs);
    let feedback = e.feedback();
    Strength {
        score: u8::from(e.score()),
        warning: feedback.and_then(|f| f.warning()).map(|w| w.to_string()),
        suggestions: feedback
            .map(|f| f.suggestions().iter().map(|s| s.to_string()).collect())
            .unwrap_or_default(),
    }
}

#[cfg(all(test, feature = "strength"))]
mod tests {
    use super::*;

    #[test]
    fn a_common_password_is_weak_and_says_why() {
        let s = check("password1", &[]);
        assert!(s.score < 3, "{s:?}");
        assert!(s.warning.is_some(), "{s:?}");
    }

    #[test]
    fn the_email_counts_against_the_password() {
        let email = "rosalind.franklin@example.test";
        let s = check("rosalindfranklin", &[email, "rosalind.franklin"]);
        assert!(s.score < 3, "{s:?}");
    }

    #[test]
    fn a_long_random_password_is_strong() {
        let s = check("vX9#qL2!mZ7$wR4@tK8%", &[]);
        assert!(s.score >= 3, "{s:?}");
        assert!(s.score <= 4);
    }
}
