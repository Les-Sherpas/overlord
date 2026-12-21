//! The one-off upgrade: an overlord that reached Mimic through a `mimic` provider of `models.yml` (its key a `!command`, a
//! variable's name or the literal) gets `mimic.url` and `<state>/mimic-key` from it, once: only while `mimic.url` is unset.
//! The file itself is kept as `models.yml.pre-mimic` by the first write of overlordd's own ([`super::models_yml`]).

use overlord_core::Env;

use super::config;
use super::models_yml;
use crate::config::daemon::DaemonFile;
use crate::models_file::resolve_value;

/// What [`run`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to do, and why.
    Skipped(&'static str),
    /// `mimic.url` set to this, and the key written.
    Taken(String),
    /// Nothing written, and why: setup asks for them.
    Failed(String),
}

/// Take `mimic.url` and the key from an older `models.yml`'s `mimic` provider, when `mimic.url` is unset.
pub async fn run(env: &Env) -> Outcome {
    match config::url(env) {
        Ok(Some(_)) => return Outcome::Skipped("mimic.url is set"),
        Ok(None) => {}
        Err(e) => return Outcome::Failed(e.message().to_owned()),
    }
    let (url, key) = match older_provider(env).await {
        Ok(taken) => taken,
        Err(outcome) => return outcome,
    };
    // A key the file could not be paired with is refused before anything is written: while `mimic.url` is unset this
    // runs again at the next start, and a key already kept (one entered in setup since) stays.
    let needs_key = !matches!(config::key(env), Ok(Some(_)));
    if needs_key && let Err(e) = config::checked_key(&key) {
        return Outcome::Failed(e.message().to_owned());
    }
    if let Err(e) = DaemonFile::of(env).write(config::URL_SETTING, &url) {
        return Outcome::Failed(e.message().to_owned());
    }
    if needs_key && let Err(e) = config::write_key(env, &key) {
        return Outcome::Failed(e.message().to_owned());
    }
    Outcome::Taken(url)
}

/// The address and the key an older `models.yml`'s `mimic` provider gives; the outcome [`run`] answers when it gives
/// none.
async fn older_provider(env: &Env) -> Result<(String, String), Outcome> {
    let (path, text) = match models_yml::read_active(env) {
        Ok(Some(file)) => file,
        Ok(None) => return Err(Outcome::Skipped("no models.yml")),
        Err(e) => return Err(Outcome::Failed(e.report())),
    };
    if models_yml::generated(&text) {
        // overlordd's own file (mimic.url cleared by hand since): no older install to take from.
        return Err(Outcome::Skipped("models.yml is overlordd's own"));
    }
    let Some(legacy) = models_yml::legacy_mimic(&path, &text) else {
        return Err(Outcome::Skipped("models.yml has no mimic provider"));
    };
    let url = config::normalize_url(&legacy.base_url)
        .map_err(|e| Outcome::Failed(e.message().to_owned()))?;
    let Some(value) = legacy.api_key else {
        return Err(Outcome::Failed(
            "models.yml's mimic provider has no apiKey".to_owned(),
        ));
    };
    let Some(key) = resolve_value(&value, env).await.filter(|k| !k.is_empty()) else {
        return Err(Outcome::Failed(
            "models.yml's mimic provider gives no apiKey: its command failed or printed nothing"
                .to_owned(),
        ));
    };
    Ok((url, key))
}
