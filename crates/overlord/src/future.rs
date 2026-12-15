//! The crate's boxed fallible future, shared by the session backend, the daemon passes and the close hooks.

use std::pin::Pin;

use overlord_core::Error;

/// A boxed future of `Result<T, Error>`: `Send`, so a server task or a daemon pass can await it.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;
