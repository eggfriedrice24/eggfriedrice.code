//! One module per command. Each one parses nothing and decides little: it turns its
//! arguments into protocol calls, and the replies into text for `output`.

pub(crate) mod away;
pub(crate) mod compact;
pub(crate) mod config;
pub(crate) mod context;
pub(crate) mod conversation;
pub(crate) mod copy;
pub(crate) mod device;
pub(crate) mod diff;
pub(crate) mod history;
pub(crate) mod jobs;
pub(crate) mod login;
pub(crate) mod logout;
pub(crate) mod models;
pub(crate) mod new;
pub(crate) mod paths;
pub(crate) mod project;
pub(crate) mod push;
pub(crate) mod resume;
pub(crate) mod sandbox;
pub(crate) mod search;
pub(crate) mod send;
pub(crate) mod settings;
pub(crate) mod shell;
pub(crate) mod status;
pub(crate) mod undo;
pub(crate) mod warm;
