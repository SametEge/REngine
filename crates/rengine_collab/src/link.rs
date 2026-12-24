//! Invitation links. A link holds everything needed to find the room, to recognize the
//! real one and to be recognized by it, so it is as private as a key.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

use crate::message::Key;

const PREFIX: &str = "rengine://join/";
const VERSION: u8 = 1;
/// Addresses in one link.
pub const MAX_HOSTS: usize = 4;

/// Address and identity of a room.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Address {
    /// Room identity, also the name of its local folder.
    pub room: Uuid,
    /// Public key that only the real room can answer for.
    pub identity: [u8; 32],
    /// Names or IP addresses, tried in order.
    pub hosts: Vec<String>,
    /// TCP port.
    pub port: u16,
}

/// Content of an invitation link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    /// Room to join.
    pub address: Address,
    /// Proof of the invitation.
    pub key: Key,
}

/// The text is not a usable link.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum LinkError {
    /// Something else was pasted.
    #[error("This is not a room invitation. Copy the whole link again.")]
    NotALink,
    /// Characters are missing or changed.
    #[error("The invitation is incomplete. Copy the whole link again.")]
    Damaged,
    /// A newer editor made the link.
    #[error("This invitation needs a newer version of REngine.")]
    Newer,
}

fn checksum(data: &[u8]) -> [u8; 4] {
    let sum = Sha256::digest(data);
    [sum[0], sum[1], sum[2], sum[3]]
}

/// Characters of host names and of IPv4 and IPv6 addresses.
pub fn valid_host(host: &str) -> bool {
    (1..=253).contains(&host.len())
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}

impl Invite {
    /// Text to send to a friend.
    pub fn text(&self) -> String {
        let mut data = vec![VERSION];
        data.extend(self.address.room.as_bytes());
        data.extend(self.address.identity);
        data.extend(self.key.id);
        data.extend(self.key.secret);
        data.extend(self.address.port.to_be_bytes());
        for host in self.address.hosts.iter().take(MAX_HOSTS) {
            data.push(host.len() as u8);
            data.extend(host.as_bytes());
        }
        data.extend(checksum(&data));
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(data))
    }

    /// Read a pasted link. Line breaks and spaces from a chat window do not matter.
    pub fn parse(text: &str) -> Result<Self, LinkError> {
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let start = text.find(PREFIX).ok_or(LinkError::NotALink)?;
        let code: String = text[start + PREFIX.len()..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .take(4096)
            .collect();
        let data = URL_SAFE_NO_PAD
            .decode(code)
            .map_err(|_| LinkError::Damaged)?;
        if data.first().is_some_and(|v| *v > VERSION) {
            return Err(LinkError::Newer);
        }
        let read = || {
            let (body, sum) = data.split_last_chunk::<4>()?;
            if checksum(body) != *sum {
                return None;
            }
            let (_, rest) = body.split_first()?;
            let (room, rest) = rest.split_first_chunk::<16>()?;
            let (identity, rest) = rest.split_first_chunk::<32>()?;
            let (id, rest) = rest.split_first_chunk::<16>()?;
            let (secret, rest) = rest.split_first_chunk::<32>()?;
            let (port, mut rest) = rest.split_first_chunk::<2>()?;
            let mut hosts = vec![];
            while let Some((&len, tail)) = rest.split_first() {
                let (host, tail) = tail.split_at_checked(len.into())?;
                let host = std::str::from_utf8(host).ok().filter(|h| valid_host(h))?;
                hosts.push(host.to_owned());
                rest = tail;
            }
            let port = u16::from_be_bytes(*port);
            if !(1..=MAX_HOSTS).contains(&hosts.len()) || port == 0 {
                return None;
            }
            Some(Self {
                address: Address {
                    room: Uuid::from_bytes(*room),
                    identity: *identity,
                    hosts,
                    port,
                },
                key: Key {
                    id: *id,
                    secret: *secret,
                },
            })
        };
        read().ok_or(LinkError::Damaged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Invite {
        Invite {
            address: Address {
                room: Uuid::from_u128(7),
                identity: [3; 32],
                hosts: vec!["192.168.1.20".into(), "ev.example.org".into(), "::1".into()],
                port: 47_800,
            },
            key: Key {
                id: [1; 16],
                secret: [2; 32],
            },
        }
    }

    #[test]
    fn a_link_survives_a_chat_window() -> Result<(), LinkError> {
        let text = sample().text();
        assert_eq!(Invite::parse(&text)?, sample());
        let (a, b) = text.split_at(60);
        assert_eq!(Invite::parse(&format!("Gel! {a}\n {b}. Hadi"))?, sample());
        Ok(())
    }

    #[test]
    fn damaged_and_foreign_text_is_refused_without_a_connection() {
        let text = sample().text();
        assert_eq!(Invite::parse("https://a.b"), Err(LinkError::NotALink));
        assert_eq!(Invite::parse(""), Err(LinkError::NotALink));
        for cut in PREFIX.len()..text.len() {
            assert_eq!(
                Invite::parse(&text[..cut]),
                Err(LinkError::Damaged),
                "{cut}"
            );
        }
        let mut changed = text.into_bytes();
        let last = changed.len() - 9;
        changed[last] = if changed[last] == b'A' { b'B' } else { b'A' };
        let changed = String::from_utf8_lossy(&changed).into_owned();
        assert_eq!(Invite::parse(&changed), Err(LinkError::Damaged));
        let mut newer = vec![VERSION + 1];
        newer.extend([0; 20]);
        let newer = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(newer));
        assert_eq!(Invite::parse(&newer), Err(LinkError::Newer));
        let mut bad = sample();
        bad.address.hosts = vec!["a b/..".into()];
        assert_eq!(Invite::parse(&bad.text()), Err(LinkError::Damaged));
    }

    #[test]
    fn secrets_do_not_appear_in_debug_output() {
        assert!(format!("{:?}", sample()).contains("Key(…)"));
    }
}
