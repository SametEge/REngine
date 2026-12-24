//! The endpoint, model and key share one credential so they cannot be mixed
//! across an interrupted settings change. No project or file fallback exists.

use std::{thread, time::Duration};

use super::{Account, Error, Provider, http};
use tokio::task::spawn_blocking;
use zeroize::Zeroizing;

pub(super) trait Vault: Send + 'static {
    fn get(&self, provider: Provider) -> Result<Vec<u8>, Error>;
    fn put(&self, provider: Provider, bytes: &[u8]) -> Result<(), Error>;
    fn delete(&self, provider: Provider) -> Result<(), Error>;
}

pub(super) struct Native;

pub(super) struct Slot(pub(super) uuid::Uuid);

fn entry(provider: Provider, id: Option<uuid::Uuid>) -> Result<keyring::Entry, Error> {
    let slot = match provider {
        Provider::OpenAi => "openai",
        Provider::Anthropic => "anthropic",
        Provider::Gemini => "gemini",
        Provider::OpenRouter => "openrouter",
        Provider::Ollama => "ollama",
        Provider::Compatible => "compatible",
        Provider::Codex => return Err(Error::Settings),
    };
    let name = id.map(|v| format!("{slot}-{v}"));
    keyring::Entry::new(
        "io.github.SametEge.REngine.ai.v1",
        name.as_deref().unwrap_or(slot),
    )
    .map_err(|_| Error::Vault)
}

trait Address: Send + 'static {
    fn id(&self) -> Option<uuid::Uuid>;
}
impl Address for Native {
    fn id(&self) -> Option<uuid::Uuid> {
        None
    }
}
impl Address for Slot {
    fn id(&self) -> Option<uuid::Uuid> {
        Some(self.0)
    }
}
impl<T: Address> Vault for T {
    fn get(&self, provider: Provider) -> Result<Vec<u8>, Error> {
        entry(provider, self.id())?
            .get_secret()
            .map_err(|error| match error {
                keyring::Error::NoEntry => Error::Disconnected,
                _ => Error::Vault,
            })
    }

    fn put(&self, provider: Provider, bytes: &[u8]) -> Result<(), Error> {
        entry(provider, self.id())?
            .set_secret(bytes)
            .map_err(|_| Error::Vault)
    }

    fn delete(&self, provider: Provider) -> Result<(), Error> {
        erase(&entry(provider, self.id())?).map_err(|_| Error::Vault)
    }
}

/// Delete a saved key for good. Windows can lose a deletion while another program saves a key,
/// and says nothing about it. Therefore the key has to be missing a moment later.
pub(crate) fn erase(entry: &keyring::Entry) -> Result<(), keyring::Error> {
    for _ in 0..10 {
        match entry.delete_credential() {
            Ok(()) => thread::sleep(Duration::from_millis(300)),
            Err(keyring::Error::NoEntry) => return Ok(()),
            Err(error) => return Err(error),
        }
    }
    let why = "the key keeps coming back";
    Err(keyring::Error::Invalid("entry".into(), why.into()))
}

pub(super) async fn connect(vault: impl Vault, account: Account) -> Result<(), Error> {
    http::probe(&account).await?;
    store(vault, account).await
}

pub(super) async fn store(vault: impl Vault, account: Account) -> Result<(), Error> {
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
