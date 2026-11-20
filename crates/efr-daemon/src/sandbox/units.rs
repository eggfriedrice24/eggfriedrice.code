//! The user's unit config dir (efr's auto spec 10.8, plan PB34). A named change of a
//! user unit wrote links there, and efrd copied the dir before the call, so `efr undo`
//! brought the links back.
//!
//! Since efr reads no line for a need (efr's r014 plan, decision 4), efrd makes no new
//! copy of the dir. The undo side stays for one release: an undo that sets links of an
//! older turn back there tells the user that systemd reads them only at its next
//! reload.

use std::path::{Path, PathBuf};

/// The user's unit config dir, where `systemctl --user` writes its links.
pub(crate) fn config_dir(home: &Path) -> PathBuf {
    home.join(".config/systemd/user")
}
