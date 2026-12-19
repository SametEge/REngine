//! The endpoint, model and key share one credential so they cannot be mixed
//! across an interrupted settings change. No project or file fallback exists.

use super::{Account, Error, Provider, http};
use tokio::task::spawn_blocking;
use zeroize::Zeroizing;

pub(super) trait Vault: Send + 'static {
    fn get(&self, provider: Provider) -> Result<Vec<u8>, Error>;
    fn put(&self, provider: Provider, bytes: &[u8]) -> Result<(), Error>;
    fn delete(&self, provider: Provider) -> Result<(), Error>;
}

pub(super) struct Native;

fn entry(provider: Provider) -> Result<keyring::Entry, Error> {
    let slot = match provider {
        Provider::OpenAi => "openai",
        Provider::Anthropic => "anthropic",
        Provider::Gemini => "gemini",
        Provider::OpenRouter => "openrouter",
        Provider::Ollama => "ollama",
        Provider::Compatible => "compatible",
    };
    keyring::Entry::new("io.github.SametEge.REngine.ai.v1", slot).map_err(|_| Error::Vault)
}

impl Vault for Native {
    fn get(&self, provider: Provider) -> Result<Vec<u8>, Error> {
        entry(provider)?.get_secret().map_err(|error| match error {
            keyring::Error::NoEntry => Error::Disconnected,
            _ => Error::Vault,
        })
    }

    fn put(&self, provider: Provider, bytes: &[u8]) -> Result<(), Error> {
        entry(provider)?.set_secret(bytes).map_err(|_| Error::Vault)
    }

    fn delete(&self, provider: Provider) -> Result<(), Error> {
        match entry(provider)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(Error::Vault),
        }
    }
}

pub(super) async fn connect(vault: impl Vault, account: Account) -> Result<(), Error> {
    http::probe(&account).await?;
    spawn_blocking(move || {
        // Validation excludes line breaks from all three fields.
        let data = Zeroizing::new(format!(
            "{}\n{}\n{}",
            account.endpoint, account.model, account.key
        ));
        vault.put(account.provider, data.as_bytes())
    })
    .await
    .map_err(|_| Error::Vault)?
}

pub(super) async fn load(vault: impl Vault, provider: Provider) -> Result<Account, Error> {
    spawn_blocking(move || {
        let data = Zeroizing::new(vault.get(provider)?);
        let text = std::str::from_utf8(&data).map_err(|_| Error::Vault)?;
        let (endpoint, rest) = text.split_once('\n').ok_or(Error::Vault)?;
        let (model, key) = rest.split_once('\n').ok_or(Error::Vault)?;
        let account = Account {
            provider,
            model: model.to_owned(),
            endpoint: endpoint.to_owned(),
            key: key.to_owned(),
        };
        // A stored credential is still subject to origin and key policy.
        http::endpoint(&account).map_err(|_| Error::Vault)?;
        Ok(account)
    })
    .await
    .map_err(|_| Error::Vault)?
}

pub(super) async fn disconnect(vault: impl Vault, provider: Provider) -> Result<(), Error> {
    spawn_blocking(move || vault.delete(provider))
        .await
        .map_err(|_| Error::Vault)?
}
