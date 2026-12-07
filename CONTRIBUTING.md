# Contributing to Prio

Thanks for your interest. Prio is mainly built by one person, so open an issue before starting anything large. That way we can agree on the approach before you spend time on it.

## Licensing

Prio is licensed under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-only).

Before a contribution can be merged, you need to agree to the [Contributor License Agreement](CLA.md). You keep the copyright in your work. The agreement lets the maintainer also offer Prio under other terms, such as a paid hosted service. Tick the CLA box in the pull request template; you only do this once.

## Making a change

- Build and run the checks described in the [README](README.md) → "Development", for the parts you touched: Rust, web or Android.
- Keep pull requests focused: one change per PR, with tests for behaviour changes.
- The user experience follows Google Tasks closely. Where Prio deliberately differs, it is recorded in `docs/superpowers/phase2-differences.md` (web) and `phase3-differences.md` (Android). Please don't change look or behaviour without discussing it first.
- Never commit real personal data, such as a Google Takeout export, a sync key, or a keystore. Tests use synthetic fixtures only.
