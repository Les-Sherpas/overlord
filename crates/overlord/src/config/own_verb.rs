//! A settings row whose editor is another verb than `config set` (a scout's switch, a
//! schedule's, a session's model, the workspace's name): the settings page writes it by running that verb.

use overlord_core::Error;

/// Runs a row's own `overlord` argv (without `overlord`); a refusal comes back as a refusal, in the verb's words.
pub trait OwnVerb: Send + Sync {
    fn run(&self, argv: &[String]) -> Result<(), Error>;
}
