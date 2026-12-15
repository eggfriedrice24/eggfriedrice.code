//! A path below the home directory as the texts for the user write it: `~/...`.
//!
//! The one rule of efrd's texts, of the rows of each client and of the words of a job
//! row ([`JobFacts::words`](crate::JobFacts::words)).

use std::path::Path;

/// `path` with `home` as `~`: `~/.config/autostart`, `~` for the home directory itself,
/// and `path` as it is when it is not below `home` or when `home` is `None`.
///
/// ```
/// use std::path::Path;
///
/// use efr_protocol::tilde;
///
/// let home = Some(Path::new("/home/u"));
/// assert_eq!(tilde(Path::new("/home/u/.config/autostart"), home), "~/.config/autostart");
/// assert_eq!(tilde(Path::new("/home/u"), home), "~");
/// assert_eq!(tilde(Path::new("/etc/hosts"), home), "/etc/hosts");
/// assert_eq!(tilde(Path::new("/home/u/a"), None), "/home/u/a");
/// ```
pub fn tilde(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
