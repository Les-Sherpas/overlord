//! The App as the broker's token source (`github.token-source = "app"`).

use std::path::Path;
use std::sync::Arc;

use overlord_core::{Clock, Error};

use super::{API_ROOT, GithubAppMinter, ReqwestGithub};
use crate::github_broker::{GithubTokenSource, IssuedToken, TokenRequest, TokenSourceKind};
use crate::rpc::backend::BoxFuture;

impl GithubTokenSource for GithubAppMinter {
    fn issue(&self, req: &TokenRequest) -> BoxFuture<'_, IssuedToken> {
        let (repo, workflows, main) = (req.repo.clone(), req.workflows, req.main_session);
        Box::pin(async move {
            let token = self.session_token(&repo, workflows, main).await?;
            Ok(IssuedToken {
                token: token.token,
                expires_at: Some(token.expires_at),
                source: TokenSourceKind::App,
            })
        })
    }
}

/// The `app` source of the state dir `dir`, talking to api.github.com; refused, naming the fix, when no App is
/// registered there.
pub fn app_source(dir: &Path, clock: Arc<dyn Clock>) -> Result<Arc<dyn GithubTokenSource>, Error> {
    let http = Arc::new(ReqwestGithub::new(API_ROOT)?);
    match GithubAppMinter::from_state_dir(dir, http, clock)? {
        Some(minter) => Ok(Arc::new(minter)),
        None => Err(Error::refused(
            "github.token-source is app but no GitHub App is registered in the state dir: run scripts/github-app/exchange.sh <code>, or set github.token-source to account",
        )),
    }
}
