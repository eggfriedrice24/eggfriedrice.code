//! What the CLI knows about the terminal: the variables that decide colour and
//! formatting, which standard streams are terminals, and the window size.
//!
//! `efr-render` reads nothing itself; this module turns these facts into its
//! `RenderOptions`.

use std::fmt;
use std::io::{self, IsTerminal as _};
use std::os::fd::AsFd as _;

use efr_config::AutoOnOff;
use efr_render::{ColourMode, Glyphs, RenderOptions, WidthMethod};

use crate::settings::Settings;

/// The terminal facts that come from the environment and the standard streams.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TermFacts {
    /// `NO_COLOR` is set to a non-empty value (no-color.org).
    pub(crate) no_color: bool,
    /// `TERM`, when set and not empty.
    pub(crate) term: Option<String>,
    /// `COLORTERM`, when set and not empty.
    pub(crate) colorterm: Option<String>,
    /// Stdout is a terminal.
    pub(crate) stdout_tty: bool,
    /// Stderr is a terminal.
    pub(crate) stderr_tty: bool,
    /// Stdin is a terminal, so one-key answers can be read from it.
    pub(crate) stdin_tty: bool,
    /// `TERM_PROGRAM`, when set and not empty, such as `ghostty`.
    pub(crate) term_program: Option<String>,
    /// `TERM_PROGRAM_VERSION`, when set and not empty, such as `1.3.1`.
    pub(crate) term_program_version: Option<String>,
    /// The output goes through a terminal multiplexer ([`multiplexed`]), which counts
    /// widths itself and may pass a sequence on to any terminal.
    pub(crate) multiplexer: bool,
    /// `TMUX` is set: the output goes through tmux, whose option `set-clipboard` decides
    /// whether a clipboard write (OSC 52) goes on ([`clipboard_writes`]).
    ///
    /// [`clipboard_writes`]: Self::clipboard_writes
    pub(crate) tmux: bool,
    /// `STY` is set: the output goes through GNU screen, which takes no clipboard write.
    pub(crate) gnu_screen: bool,
    /// `WT_SESSION` is set: the terminal is Windows Terminal.
    pub(crate) wt_session: bool,
    /// `SSH_CONNECTION` is set and not empty: `efr` runs over SSH, so a `file://` link
    /// would open a file of another machine.
    pub(crate) ssh: bool,
    /// The locale is UTF-8 (`LC_ALL`, else `LC_CTYPE`, else `LANG`), so efr's own lines
    /// use the Unicode glyphs; else their ASCII forms ([`utf8_locale`]).
    pub(crate) utf8: bool,
}

impl TermFacts {
    /// Reads the facts from this process.
    pub(crate) fn from_process() -> TermFacts {
        // NOTE: efr_stdx::env::Var names only the EFR_* variables, and these are
        // terminal conventions that efr does not own; the CLI is the composition root
        // that decides the output format, so it reads them here, once.
        let text = |name: &str| {
            std::env::var_os(name)
                .and_then(|value| value.into_string().ok())
                .filter(|value| !value.is_empty())
        };
        TermFacts {
            no_color: std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()),
            term: text("TERM"),
            colorterm: text("COLORTERM"),
            stdout_tty: io::stdout().is_terminal(),
            stderr_tty: io::stderr().is_terminal(),
            stdin_tty: io::stdin().is_terminal(),
            term_program: text("TERM_PROGRAM"),
            term_program_version: text("TERM_PROGRAM_VERSION"),
            multiplexer: multiplexed(|name| std::env::var_os(name).is_some(), text("TERM")),
            tmux: std::env::var_os("TMUX").is_some(),
            gnu_screen: std::env::var_os("STY").is_some(),
            wt_session: std::env::var_os("WT_SESSION").is_some(),
            ssh: text("SSH_CONNECTION").is_some(),
            utf8: utf8_locale(text("LC_ALL"), text("LC_CTYPE"), text("LANG")),
        }
    }

    /// The colours the output may use: none under `NO_COLOR`, 24-bit when `COLORTERM`
    /// says `truecolor` or `24bit`, otherwise the 16-colour palette.
    pub(crate) fn colour(&self) -> ColourMode {
        if self.no_color {
            return ColourMode::None;
        }
        match self.colorterm.as_deref() {
            Some(value)
                if value.eq_ignore_ascii_case("truecolor")
                    || value.eq_ignore_ascii_case("24bit") =>
            {
                ColourMode::TrueColor
            }
            _ => ColourMode::Ansi16,
        }
    }

    /// True when replies are rendered: stdout is a terminal and `TERM` is not `dumb`.
    /// Otherwise the raw markdown is written.
    pub(crate) fn formats_stdout(&self) -> bool {
        self.stdout_tty && self.term.as_deref() != Some("dumb")
    }

    /// True when efr's own lines on stderr are painted: stderr is a terminal and `TERM`
    /// is not `dumb`.
    pub(crate) fn formats_stderr(&self) -> bool {
        self.stderr_tty && self.term.as_deref() != Some("dumb")
    }

    /// Whether the terminal takes a clipboard write (OSC 52) of `efr copy`: GNU screen
    /// and the Linux console (`TERM=linux`) take none, tmux decides by its option
    /// `set-clipboard`, and any other terminal gets the write, because efr cannot ask
    /// it.
    pub(crate) fn clipboard_writes(&self) -> ClipboardWrites {
        if self.gnu_screen || self.term.as_deref() == Some("linux") {
            ClipboardWrites::Refused
        } else if self.tmux {
            ClipboardWrites::AskTmux
        } else {
            ClipboardWrites::Taken
        }
    }

    /// True when `TERM_PROGRAM` names Ghostty. Behind a multiplexer it names the outer
    /// terminal, so a caller that writes to the terminal itself also checks
    /// [`multiplexer`](Self::multiplexer). The width of text, the progress bar and the
    /// desktop notice ask this one test.
    pub(crate) fn ghostty(&self) -> bool {
        self.term_program.as_deref().is_some_and(|name| name.eq_ignore_ascii_case("ghostty"))
    }

    /// True when a sequence that only some terminals know (the progress bar, the
    /// desktop notice) goes out with `setting`: `on` and `auto` only when replies are
    /// formatted, `auto` only in a terminal that is `known` to handle it and not through
    /// a multiplexer, `off` never.
    pub(crate) fn allows(&self, setting: AutoOnOff, known: bool) -> bool {
        if !self.formats_stdout() {
            return false;
        }
        match setting {
            AutoOnOff::On => true,
            AutoOnOff::Auto => known && !self.multiplexer,
            _ => false,
        }
    }

    /// True when the terminal counts widths by grapheme cluster without being asked:
    /// Ghostty (mode 2027 is on by default there) or Rex (`TERM_PROGRAM` is `rex` in
    /// any letter case). Only [`width_method`](Self::width_method) asks it; the progress
    /// bar, the desktop notice and the paste ask [`ghostty`](Self::ghostty).
    pub(crate) fn grapheme_terminal(&self) -> bool {
        self.ghostty()
            || self.term_program.as_deref().is_some_and(|name| name.eq_ignore_ascii_case("rex"))
    }

    /// How the terminal counts the width of text: by grapheme cluster in a
    /// [`grapheme_terminal`](Self::grapheme_terminal), by code point everywhere else,
    /// also in such a terminal behind a multiplexer, which counts widths itself and
    /// keeps the outer `TERM_PROGRAM`. efr sends no `CSI ? 2027 h`, and no query decides
    /// it: a query needs a reply on stdin, which would take the keys typed ahead for the
    /// shell.
    pub(crate) fn width_method(&self) -> WidthMethod {
        if self.grapheme_terminal() && !self.multiplexer {
            WidthMethod::Grapheme
        } else {
            WidthMethod::CodePoint
        }
    }

    /// The options for rendering on a terminal `width` columns wide with the colours,
    /// the palette and the themes of `settings`.
    pub(crate) fn render_options(&self, width: u16, settings: &Settings) -> RenderOptions {
        RenderOptions::new(width)
            .with_colour(self.colour())
            .with_palette(settings.palette.clone())
            .with_theme(settings.theme)
            .with_code_theme(settings.code_theme.clone())
            .with_code_theme_ansi(settings.code_theme_ansi.clone())
            .with_width_method(self.width_method())
            .with_glyphs(Glyphs::for_locale(self.utf8))
            .with_terminal(self.formats_stdout())
    }
}

/// Whether the terminal takes a clipboard write ([`TermFacts::clipboard_writes`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipboardWrites {
    /// The write goes out.
    Taken,
    /// tmux passes it on only when its option `set-clipboard` is `on`; efr asks it.
    AskTmux,
    /// The terminal takes no such write.
    Refused,
}

/// True when the locale is UTF-8, by the rule of the zsh plugin: the first of
/// `LC_ALL`, `LC_CTYPE` and `LANG` that is set (and not empty) names a UTF-8 code set,
/// such as `en_US.UTF-8` or `C.utf8`. With none set the locale is `C`, which is not.
pub(crate) fn utf8_locale(
    lc_all: Option<String>,
    lc_ctype: Option<String>,
    lang: Option<String>,
) -> bool {
    let Some(locale) = lc_all.or(lc_ctype).or(lang) else {
        return false;
    };
    let Some((_, codeset)) = locale.split_once('.') else {
        return false;
    };
    let codeset = codeset.to_ascii_lowercase();
    codeset.starts_with("utf-8") || codeset.starts_with("utf8")
}

/// True when the output goes through a terminal multiplexer: tmux (`TMUX`), GNU screen
/// (`STY`) or zellij (`ZELLIJ`) is set (`set` says whether a variable is set), or
/// `term`, the value of `TERM`, starts with `screen` or `tmux`.
pub(crate) fn multiplexed(set: impl Fn(&str) -> bool, term: Option<String>) -> bool {
    ["TMUX", "STY", "ZELLIJ"].into_iter().any(set)
        || term.is_some_and(|term| term.starts_with("screen") || term.starts_with("tmux"))
}

/// `options` for a terminal `width` columns wide; everything else stays.
pub(crate) fn at_width(options: &RenderOptions, width: u16) -> RenderOptions {
    options.clone().with_width(width)
}

/// The terminal's background, for `render.theme = "auto"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Background {
    Dark,
    Light,
}

impl Background {
    /// The background that `EFR_TERMINAL_BG` names, `dark` or `light` in any letter
    /// case; the value itself when it names neither.
    pub(crate) fn from_name(value: &str) -> Result<Background, String> {
        match value.trim() {
            name if name.eq_ignore_ascii_case("dark") => Ok(Background::Dark),
            name if name.eq_ignore_ascii_case("light") => Ok(Background::Light),
            _ => Err(value.to_owned()),
        }
    }

    /// The name, as `EFR_TERMINAL_BG` writes it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Background::Dark => "dark",
            Background::Light => "light",
        }
    }
}

/// A terminal size in character cells. Zero means unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

/// Where the window size comes from: the terminal on stdout, or a fixed size in tests.
pub(crate) trait Screen: Send + Sync + fmt::Debug {
    /// The current size; asked again before every redraw, so a resize is noticed.
    fn size(&self) -> Size;
}

/// The window size of the terminal on stdout, through `TIOCGWINSZ`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StdoutScreen;

impl Screen for StdoutScreen {
    fn size(&self) -> Size {
        rustix::termios::tcgetwinsize(io::stdout())
            .map(|size| Size { cols: size.ws_col, rows: size.ws_row })
            .unwrap_or_default()
    }
}

/// The name of the terminal on stdin, such as `/dev/pts/3`, for a prompt typed by
/// hand without the plugin's context.
pub(crate) fn stdin_tty_name() -> Option<String> {
    let stdin = io::stdin();
    let name = rustix::termios::ttyname(stdin.as_fd(), Vec::new()).ok()?;
    name.into_string().ok()
}

#[cfg(test)]
mod tests;
