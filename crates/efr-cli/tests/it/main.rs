//! The integration tests of efr-cli: one test binary with one module per area
//! (CONVENTIONS.md, tests). `binary` runs the built `efr` against a fake daemon,
//! `picker` runs the picker of `efr resume` with a fake fzf, `plugin` drives the zsh
//! plugin, `smoke` runs `efr` against a real daemon and `search_cost` measures `efr
//! search --picker`, the command of each key of the picker, and `,resume` up to its
//! first rows. `glyphs` checks that no source file writes a glyph of the table as a
//! literal. `notice` runs the hidden `efr notice` on a pseudo-terminal and in a pipe.
//! `stop` sends Ctrl+Z (SIGTSTP) to an `efr` that follows no turn. `members` takes each
//! wire member of 0.0.17 from a `TestDaemon` to the row that `efr` prints.
//! `fake_daemon` holds the connection of the fake daemon that `binary`, `notice`,
//! `picker`, `search_cost` and `perf` share.
//! nextest names a test `efr-cli::it <module>::<test>`; `-E 'test(/^plugin::/)'`
//! picks one module.

// NOTE: an integration test crate is always built with cfg(test); saying so lets
// clippy treat its helpers as test code, as it does for unit tests.
#![cfg(test)]

mod binary;
mod fake_daemon;
mod glyphs;
mod members;
mod notice;
mod perf;
mod picker;
mod plugin;
mod plugin_cost;
mod search_cost;
mod smoke;
mod stop;
