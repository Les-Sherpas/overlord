//! Session files as overlord reads them: a session file's entries (`entry`), the model a session records (`session`)
//! and an incremental read from a cursor (`cursor`).

pub mod cursor;
pub mod entry;
pub mod session;
pub mod tools;
