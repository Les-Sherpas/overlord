//! What overlordd tells sessions in these tests: every notice recorded as `(session, text)`, with a refusal of the next
//! one on demand.

use std::sync::Mutex;

use crate::notice::{Notify, RecordingNotify};
use crate::rpc::backend::BoxFuture;
use overlord_core::Error;

/// Every notice recorded (`recorded.sent`); `fail_next` refuses the next one, as a stopped child does.
#[derive(Debug, Default)]
pub struct Told {
    pub recorded: RecordingNotify,
    /// Every notice tried, refused ones included.
    pub tries: Mutex<usize>,
    fail_next: Mutex<Option<String>>,
}

impl Told {
    /// The notices delivered, in order: `(session, text)`.
    pub fn sent(&self) -> Vec<(String, String)> {
        self.recorded.sent.lock().unwrap().clone()
    }

    /// The `[tag] subject` line of every notice delivered that starts with `prefix`.
    pub fn heads(&self, prefix: &str) -> Vec<String> {
        self.sent()
            .iter()
            .map(head)
            .filter(|h| h.starts_with(prefix))
            .map(str::to_owned)
            .collect()
    }

    /// The next notice is refused with `why`.
    pub fn fail_next(&self, why: &str) {
        *self.fail_next.lock().unwrap() = Some(why.to_owned());
    }

    /// Every notice from now on is refused with `why`, until `None`.
    pub fn refuse(&self, why: Option<&str>) {
        *self.recorded.refuse.lock().unwrap() = why.map(str::to_owned);
    }
}

impl Notify for Told {
    fn notify<'a>(&'a self, session: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        *self.tries.lock().unwrap() += 1;
        if let Some(why) = self.fail_next.lock().unwrap().take() {
            return Box::pin(async move { Err(Error::refused(why)) });
        }
        self.recorded.notify(session, text)
    }
}

/// A notice's `[tag] subject` line.
pub fn head(n: &(String, String)) -> &str {
    n.1.lines().next().unwrap_or("")
}

/// A notice's body: what follows its `from` line and the blank line after it.
pub fn body(n: &(String, String)) -> &str {
    n.1.split_once("\n\n").map_or("", |(_, b)| b)
}
