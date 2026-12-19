//! Local-only AI boundary. The worker returns a proposal for project validation.

use rengine_core::OpBatch;
use thiserror::Error;
use tokio::sync::oneshot;

/// Provider-independent input contract. The schema has no external references.
pub const SCENE_TOOLS_SCHEMA: &str = include_str!("../../../docs/scene-tools.schema.json");

/// Poll with `try_recv` from the editor. Dropping the receiver cancels interest.
pub type ProposalReceiver = oneshot::Receiver<Result<OpBatch, ProviderError>>;

/// Errors safe for the UI. Raw provider URLs, response bodies and account data stay local.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProviderError {
    /// The OS credential service could not complete the request.
    #[error("credential store unavailable")]
    CredentialStore,
    /// The provider request did not complete successfully.
    #[error("provider request failed")]
    Request,
    /// The proposed operation sequence failed validation.
    #[error("invalid scene proposal")]
    InvalidProposal,
}

// Deliberately discard the underlying error, including its Display, Debug and source chain.
impl From<keyring::Error> for ProviderError {
    fn from(_: keyring::Error) -> Self {
        Self::CredentialStore
    }
}

impl From<reqwest::Error> for ProviderError {
    fn from(_: reqwest::Error) -> Self {
        Self::Request
    }
}
