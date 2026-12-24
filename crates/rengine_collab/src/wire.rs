//! Encrypted packets over any byte stream. The room proves its identity with the key from
//! the link, and the visitor proves to know the secret of an invitation or of an earlier
//! visit. Nothing about the project or the people is readable before that.

use std::{
    future::poll_fn,
    pin::{Pin, pin},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::Poll,
    time::Duration,
};

use serde::Serialize;
use snow::{Builder, HandshakeState, StatelessTransportState};
use thiserror::Error;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    task::{unconstrained, yield_now},
    time::timeout,
};

use crate::message::{Checksum, FILE_WINDOW, Key, PROTOCOL_VERSION};

const PATTERN: &str = "Noise_NKpsk0_25519_ChaChaPoly_SHA256";
const MAGIC: [u8; 4] = *b"RNGR";
/// Magic, version and key name. Changing any of them breaks the handshake.
const PREFACE: usize = 22;
/// One public key and one authentication tag.
const HANDSHAKE: usize = 48;
const TAG: usize = 16;
/// Readable bytes in one packet.
const CHUNK: usize = 48 << 10;

const PART: u8 = 0;
const END: u8 = 1;
const FILE: u8 = 2;

const GO: u8 = 0;
const OTHER_VERSION: u8 = 1;
const BUSY: u8 = 2;
const UNKNOWN_KEY: u8 = 3;

/// The connection cannot continue.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum WireError {
    /// The network or the other side ended it.
    #[error("The connection was closed.")]
    Closed,
    /// The other side runs another version of REngine.
    #[error("The room uses another version of REngine. Everyone needs the same version.")]
    Version(u16),
    /// Too many connections right now.
    #[error("The room is busy. Try again in a moment.")]
    Busy,
    /// The room does not know the key.
    #[error("The room does not accept this invitation. Ask for a new link.")]
    UnknownKey,
    /// Something else answered, or the data was changed on its way.
    #[error("The answer did not come from the invited room.")]
    Invalid,
    /// The other side sent more than it may.
    #[error("The message is too large.")]
    TooLarge,
    /// The owner closed the room. It can open again at any time.
    #[error("The room is closed. You return by yourself when its owner opens it again.")]
    RoomClosed,
}

impl From<std::io::Error> for WireError {
    fn from(_: std::io::Error) -> Self {
        Self::Closed
    }
}
impl From<snow::Error> for WireError {
    fn from(_: snow::Error) -> Self {
        Self::Invalid
    }
}

/// Long-lived key pair of a room.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// Part that stays on the computer of the room.
    private: [u8; 32],
    /// Part in every link.
    pub public: [u8; 32],
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Identity(…)")
    }
}

impl Identity {
    /// New random identity. None without a random source.
    pub fn generate() -> Option<Self> {
        let pair = Builder::new(PATTERN.parse().ok()?)
            .generate_keypair()
            .ok()?;
        Some(Self {
            private: pair.private.try_into().ok()?,
            public: pair.public.try_into().ok()?,
        })
    }
}

fn preface(key: [u8; 16]) -> [u8; PREFACE] {
    let mut out = [0; PREFACE];
    out[..4].copy_from_slice(&MAGIC);
    out[4..6].copy_from_slice(&PROTOCOL_VERSION.to_be_bytes());
    out[6..].copy_from_slice(&key);
    out
}

/// Both directions of an encrypted connection.
pub type Sealed = Arc<StatelessTransportState>;

fn finish(state: HandshakeState) -> Result<Sealed, WireError> {
    Ok(Arc::new(state.into_stateless_transport_mode()?))
}

/// Visit a room. The caller limits the time.
pub async fn connect<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    identity: &[u8; 32],
    key: &Key,
) -> Result<Sealed, WireError> {
    let preface = preface(key.id);
    let mut noise = Builder::new(PATTERN.parse()?)
        .prologue(&preface)?
        .remote_public_key(identity)?
        .psk(0, &key.secret)?
        .build_initiator()?;
    let mut first = preface.to_vec();
    first.resize(PREFACE + HANDSHAKE, 0);
    if noise.write_message(&[], &mut first[PREFACE..])? != HANDSHAKE {
        return Err(WireError::Invalid);
    }
    stream.write_all(&first).await?;
    stream.flush().await?;
    match stream.read_u8().await? {
        GO => {}
        OTHER_VERSION => return Err(WireError::Version(stream.read_u16().await?)),
        BUSY => return Err(WireError::Busy),
        UNKNOWN_KEY => return Err(WireError::UnknownKey),
        _ => return Err(WireError::Invalid),
    }
    let mut answer = [0; HANDSHAKE];
    stream.read_exact(&mut answer).await?;
    noise.read_message(&answer, &mut [])?;
    finish(noise)
}

/// End a connection after its last answer. Closing it while a part of the greeting is
/// unread or still on its way would discard the answer.
async fn farewell<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S, unread: usize) {
    let _ = stream.shutdown().await;
    let mut rest = [0; PREFACE + HANDSHAKE];
    let _ = stream.read_exact(&mut rest[..unread]).await;
}

/// Turn a visitor away without looking at the greeting. The caller limits the time.
pub async fn busy<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) {
    if stream.write_all(&[BUSY]).await.is_ok() {
        farewell(stream, PREFACE + HANDSHAKE).await;
    }
}

/// Receive a visitor. Returns the name of the key they proved to know. The caller limits
/// the time.
pub async fn accept<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    identity: &Identity,
    secret: impl AsyncFnOnce([u8; 16]) -> Option<[u8; 32]>,
) -> Result<(Sealed, [u8; 16]), WireError> {
    let mut start = [0; PREFACE];
    stream.read_exact(&mut start).await?;
    if start[..4] != MAGIC {
        return Err(WireError::Invalid);
    }
    let theirs = u16::from_be_bytes([start[4], start[5]]);
    if theirs != PROTOCOL_VERSION {
        let [high, low] = PROTOCOL_VERSION.to_be_bytes();
        stream.write_all(&[OTHER_VERSION, high, low]).await?;
        farewell(stream, HANDSHAKE).await;
        return Err(WireError::Version(theirs));
    }
    let mut key = [0; 16];
    key.copy_from_slice(&start[6..]);
    let mut first = [0; HANDSHAKE];
    stream.read_exact(&mut first).await?;
    // An unknown name continues with a random secret and fails like a wrong one.
    let secret = match secret(key).await {
        Some(secret) => secret,
        None => Key::generate().ok_or(WireError::Busy)?.secret,
    };
    let mut noise = Builder::new(PATTERN.parse()?)
        .prologue(&start)?
        .local_private_key(&identity.private)?
        .psk(0, &secret)?
        .build_responder()?;
    if noise.read_message(&first, &mut []).is_err() {
        stream.write_all(&[UNKNOWN_KEY]).await?;
        stream.shutdown().await?;
        return Err(WireError::UnknownKey);
    }
    let mut answer = [GO; HANDSHAKE + 1];
    if noise.write_message(&[], &mut answer[1..])? != HANDSHAKE {
        return Err(WireError::Invalid);
    }
    stream.write_all(&answer).await?;
    stream.flush().await?;
    Ok((finish(noise)?, key))
}

/// One received item.
#[derive(Debug, PartialEq, Eq)]
pub enum Packet {
    /// Complete encoded message.
    Message(Vec<u8>),
    /// Part of a file.
    File {
        /// Content it belongs to.
        digest: Checksum,
        /// Position of the first byte.
        offset: u64,
        /// Bytes.
        data: Vec<u8>,
    },
}

/// Receiving half. Packets are numbered, so a lost, repeated or reordered one ends the
/// connection instead of changing the project.
pub struct Receiver<R> {
    stream: R,
    state: Sealed,
    count: u64,
    parts: Vec<u8>,
    /// Largest accepted message. It can change while a message is on its way.
    limit: Arc<AtomicUsize>,
    /// Longest wait for a packet. A long message may take longer in total.
    pub silence: Duration,
}

impl<R: AsyncRead + Unpin> Receiver<R> {
    /// Start receiving after the handshake.
    pub fn new(stream: R, state: Sealed, limit: Arc<AtomicUsize>) -> Self {
        Self {
            stream,
            state,
            count: 0,
            parts: vec![],
            limit,
            silence: Duration::MAX,
        }
    }

    async fn sealed(&mut self) -> Result<Vec<u8>, WireError> {
        let len = usize::from(self.stream.read_u16().await?);
        if len <= TAG {
            return Err(WireError::Invalid);
        }
        let mut sealed = vec![0; len];
        self.stream.read_exact(&mut sealed).await?;
        Ok(sealed)
    }

    /// Wait for the next item. Dropping the future in between makes the stream unusable.
    pub async fn next(&mut self) -> Result<Packet, WireError> {
        loop {
            let silence = self.silence;
            let sealed = {
                let mut packet = pin!(self.sealed());
                match timeout(silence, &mut packet).await {
                    Ok(sealed) => sealed,
                    Err(_) => look_again(packet).await,
                }?
            };
            let mut open = vec![0; sealed.len()];
            let len = self
                .state
                .read_message(self.count, &sealed, &mut open)
                .map_err(|_| WireError::Invalid)?;
            self.count += 1;
            open.truncate(len);
            let (&kind, data) = open.split_first().ok_or(WireError::Invalid)?;
            match kind {
                PART | END => {
                    if data.is_empty() {
                        return Err(WireError::Invalid);
                    }
                    if self.parts.len() + data.len() > self.limit.load(Ordering::Relaxed) {
                        return Err(WireError::TooLarge);
                    }
                    self.parts.extend_from_slice(data);
                    if kind == END {
                        return Ok(Packet::Message(std::mem::take(&mut self.parts)));
                    }
                }
                FILE if self.parts.is_empty() => {
                    let (digest, data) = data.split_first_chunk().ok_or(WireError::Invalid)?;
                    let (offset, data) = data.split_first_chunk().ok_or(WireError::Invalid)?;
                    if data.is_empty() {
                        return Err(WireError::Invalid);
                    }
                    return Ok(Packet::File {
                        digest: *digest,
                        offset: u64::from_be_bytes(*offset),
                        data: data.to_vec(),
                    });
                }
                _ => return Err(WireError::Invalid),
            }
        }
    }
}

/// How often to look again at a connection that seems silent.
const LAST_LOOKS: usize = 3;

/// The time is over, but perhaps only this computer had no time to listen, for example while
/// it sent a very long message. What arrived in the meantime is no silence, so let the
/// runtime notice it before the connection counts as lost.
async fn look_again<T>(
    mut packet: Pin<&mut impl Future<Output = Result<T, WireError>>>,
) -> Result<T, WireError> {
    for _ in 0..LAST_LOOKS {
        yield_now().await;
        let look = poll_fn(|cx| Poll::Ready(packet.as_mut().poll(cx)));
        if let Poll::Ready(arrived) = unconstrained(look).await {
            return arrived;
        }
    }
    Err(WireError::Closed)
}

/// Sending half.
pub struct Sender<W> {
    stream: W,
    state: Sealed,
    count: u64,
}

impl<W: AsyncWrite + Unpin> Sender<W> {
    /// Start sending after the handshake.
    pub fn new(stream: W, state: Sealed) -> Self {
        Self {
            stream,
            state,
            count: 0,
        }
    }

    async fn packet(&mut self, open: &[u8]) -> Result<(), WireError> {
        let mut sealed = vec![0; 2 + open.len() + TAG];
        let len = self
            .state
            .write_message(self.count, open, &mut sealed[2..])
            .map_err(|_| WireError::Invalid)?;
        self.count += 1;
        let size = u16::try_from(len).map_err(|_| WireError::TooLarge)?;
        sealed[..2].copy_from_slice(&size.to_be_bytes());
        self.stream.write_all(&sealed[..2 + len]).await?;
        Ok(())
    }

    /// Send an encoded message in as many packets as it needs.
    pub async fn message(&mut self, data: &[u8]) -> Result<(), WireError> {
        let mut chunks = data.chunks(CHUNK).peekable();
        let mut open = Vec::with_capacity(CHUNK.min(data.len()) + 1);
        while let Some(chunk) = chunks.next() {
            open.clear();
            open.push(if chunks.peek().is_some() { PART } else { END });
            open.extend_from_slice(chunk);
            self.packet(&open).await?;
        }
        self.stream.flush().await?;
        Ok(())
    }

    /// Send one window of a file.
    pub async fn file(
        &mut self,
        digest: &Checksum,
        offset: u64,
        data: &[u8],
    ) -> Result<(), WireError> {
        debug_assert!(data.len() as u64 <= FILE_WINDOW);
        let mut at = offset;
        for chunk in data.chunks(CHUNK) {
            let mut open = Vec::with_capacity(chunk.len() + 41);
            open.push(FILE);
            open.extend(digest);
            open.extend(at.to_be_bytes());
            open.extend_from_slice(chunk);
            self.packet(&open).await?;
            at += chunk.len() as u64;
        }
        self.stream.flush().await?;
        Ok(())
    }

    /// Announce the end of the stream.
    pub async fn close(&mut self) {
        let _ = self.stream.shutdown().await;
    }
}

/// Bytes of a message. None only for data that JSON cannot express, which the project
/// checks exclude.
pub fn encode(message: &impl Serialize) -> Option<Vec<u8>> {
    serde_json::to_vec(message).ok()
}

#[cfg(test)]
mod tests {
    use std::task::Context;

    use tokio::io::ReadBuf;

    use super::*;
    use crate::message::{MAX_MESSAGE, Request};

    type Outcome = Result<(), Box<dyn std::error::Error>>;
    type Ends = (
        (
            Receiver<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
            Sender<tokio::io::WriteHalf<tokio::io::DuplexStream>>,
        ),
        (
            Receiver<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
            Sender<tokio::io::WriteHalf<tokio::io::DuplexStream>>,
        ),
    );

    async fn pair() -> Result<Ends, WireError> {
        let identity = Identity::generate().ok_or(WireError::Busy)?;
        let key = Key::generate().ok_or(WireError::Busy)?;
        let (mut a, mut b) = tokio::io::duplex(1 << 20);
        let known = key.clone();
        let public = identity.public;
        let (visitor, room) = tokio::join!(
            connect(&mut a, &public, &key),
            accept(&mut b, &identity, async |id| (id == known.id)
                .then_some(known.secret))
        );
        let (room, name) = room?;
        assert_eq!(name, key.id);
        let visitor = visitor?;
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        Ok((
            (
                Receiver::new(ar, visitor.clone(), Arc::new(MAX_MESSAGE.into())),
                Sender::new(aw, visitor),
            ),
            (
                Receiver::new(br, room.clone(), Arc::new(MAX_MESSAGE.into())),
                Sender::new(bw, room),
            ),
        ))
    }

    fn run(test: impl Future<Output = Outcome>) -> Outcome {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(test)
    }

    /// A connection of a computer that is too busy to notice at once what arrived.
    struct Late<S> {
        stream: S,
        looks: usize,
    }

    impl<S: AsyncRead + Unpin> AsyncRead for Late<S> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
            data: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            if self.looks > 0 {
                self.looks -= 1;
                return Poll::Pending;
            }
            Pin::new(&mut self.stream).poll_read(context, data)
        }
    }

    #[test]
    fn what_arrived_while_the_computer_was_busy_is_no_silence() -> Outcome {
        run(async {
            let ((from_room, _w), (_r, mut room)) = pair().await?;
            room.message(b"alive").await?;
            // The first look and the one at the end of the time see nothing, like all but the
            // last of those that follow.
            let stream = Late {
                stream: from_room.stream,
                looks: 1 + LAST_LOOKS,
            };
            let mut busy = Receiver::new(stream, from_room.state, from_room.limit);
            busy.silence = Duration::from_millis(20);
            assert_eq!(busy.next().await?, Packet::Message(b"alive".to_vec()));
            // Now nothing comes any more.
            assert!(matches!(busy.next().await, Err(WireError::Closed)));
            Ok(())
        })
    }

    #[test]
    fn messages_and_files_arrive_in_order() -> Outcome {
        run(async {
            let ((mut from_room, _w), (_r, mut room)) = pair().await?;
            let long = vec![7_u8; 3 * CHUNK + 5];
            let digest = [9; 32];
            tokio::try_join!(
                async {
                    room.message(b"{}").await?;
                    room.message(&long).await?;
                    room.file(&digest, 40, &long[..CHUNK + 1]).await?;
                    Ok::<_, WireError>(())
                },
                async {
                    assert_eq!(from_room.next().await?, Packet::Message(b"{}".to_vec()));
                    assert_eq!(from_room.next().await?, Packet::Message(long.clone()));
                    for (at, len) in [(40, CHUNK), (40 + CHUNK as u64, 1)] {
                        let Packet::File {
                            digest: d,
                            offset,
                            data,
                        } = from_room.next().await?
                        else {
                            return Err(WireError::Invalid);
                        };
                        assert_eq!((d, offset, data.len()), (digest, at, len));
                    }
                    Ok(())
                }
            )?;
            Ok(())
        })
    }

    #[test]
    fn a_wrong_key_room_or_version_is_told_apart() -> Outcome {
        run(async {
            let identity = Identity::generate().ok_or("random")?;
            let key = Key::generate().ok_or("random")?;
            let visit = async |known: Option<[u8; 32]>, public: [u8; 32]| {
                let (mut a, mut b) = tokio::io::duplex(1024);
                tokio::join!(
                    connect(&mut a, &public, &key),
                    accept(&mut b, &identity, async |_| known)
                )
            };
            let (visitor, room) = visit(None, identity.public).await;
            assert_eq!(visitor.err(), Some(WireError::UnknownKey));
            assert_eq!(room.err(), Some(WireError::UnknownKey));
            let (visitor, _) = visit(Some([1; 32]), identity.public).await;
            assert_eq!(visitor.err(), Some(WireError::UnknownKey));
            // Another room cannot read the first message, even when it learned the secret.
            let other = Identity::generate().ok_or("random")?;
            let (visitor, _) = visit(Some(key.secret), other.public).await;
            assert_eq!(visitor.err(), Some(WireError::UnknownKey));
            let (mut a, mut b) = tokio::io::duplex(1024);
            let mut old = preface(key.id);
            old[5] = old[5].wrapping_add(1);
            let theirs = u16::from_be_bytes([old[4], old[5]]);
            a.write_all(&old).await?;
            a.write_all(&[0; HANDSHAKE]).await?;
            let room = accept(&mut b, &identity, async |_| None).await;
            assert_eq!(room.err(), Some(WireError::Version(theirs)));
            let mut answer = [0; 3];
            a.read_exact(&mut answer).await?;
            let [high, low] = PROTOCOL_VERSION.to_be_bytes();
            assert_eq!(answer, [OTHER_VERSION, high, low]);
            Ok(())
        })
    }

    #[test]
    fn a_visitor_hears_the_reason_even_when_nobody_read_the_greeting() -> Outcome {
        run(async {
            // Only a real socket forgets an answer when it closes with unread data.
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
            let address = listener.local_addr()?;
            let identity = Identity::generate().ok_or("random")?;
            let key = Key::generate().ok_or("random")?;
            for _ in 0..20 {
                let visit = async {
                    let mut stream = tokio::net::TcpStream::connect(address).await?;
                    connect(&mut stream, &identity.public, &key).await
                };
                let refuse = async {
                    let (mut stream, _) = listener.accept().await?;
                    timeout(Duration::from_secs(5), busy(&mut stream)).await?;
                    Ok::<_, Box<dyn std::error::Error>>(())
                };
                let (visitor, refused) = tokio::join!(visit, refuse);
                refused?;
                assert_eq!(visitor.err(), Some(WireError::Busy));
            }
            // The answer to another version is as reliable, although its greeting ends earlier.
            let mut old = preface(key.id);
            old[5] = old[5].wrapping_add(1);
            for _ in 0..20 {
                let visit = async {
                    let mut stream = tokio::net::TcpStream::connect(address).await?;
                    stream.write_all(&old).await?;
                    stream.write_all(&[7; HANDSHAKE]).await?;
                    let mut answer = [0; 3];
                    stream.read_exact(&mut answer).await?;
                    Ok::<_, std::io::Error>(answer[0])
                };
                let refuse = async {
                    let (mut stream, _) = listener.accept().await?;
                    let answer = accept(&mut stream, &identity, async |_| None);
                    let answer = timeout(Duration::from_secs(5), answer).await?;
                    Ok::<_, Box<dyn std::error::Error>>(answer.err())
                };
                let (visitor, refused) = tokio::join!(visit, refuse);
                assert!(matches!(refused?, Some(WireError::Version(_))));
                assert_eq!(visitor?, OTHER_VERSION);
            }
            Ok(())
        })
    }

    #[test]
    fn changed_repeated_and_oversized_packets_end_the_connection() -> Outcome {
        run(async {
            // Capture what goes over the network, then deliver altered copies.
            let identity = Identity::generate().ok_or("random")?;
            let key = Key::generate().ok_or("random")?;
            let (mut a, mut b) = tokio::io::duplex(1 << 20);
            let (visitor, room) = tokio::join!(
                connect(&mut a, &identity.public, &key),
                accept(&mut b, &identity, async |_| Some(key.secret))
            );
            let (visitor, (room, _)) = (visitor?, room?);
            let mut sent = vec![];
            let mut sender = Sender::new(&mut sent, visitor);
            let secret = encode(&Request::Ping(0x5ec2e7)).ok_or("encode")?;
            sender.message(&secret).await?;
            let first = sender.count;
            sender.message(&vec![1; 2 * CHUNK]).await?;
            assert_eq!(first, 1);
            assert!(!sent.windows(4).any(|w| w == b"ping"));
            let one = 2 + 1 + secret.len() + TAG;
            let receive = async |data: &[u8], limit: usize| {
                let mut receiver = Receiver::new(data, room.clone(), Arc::new(limit.into()));
                loop {
                    if let Err(error) = receiver.next().await {
                        return error;
                    }
                }
            };
            assert_eq!(receive(&sent, MAX_MESSAGE).await, WireError::Closed);
            assert_eq!(receive(&sent, CHUNK).await, WireError::TooLarge);
            for at in [2, one - 1, one + 40] {
                let mut changed = sent.clone();
                changed[at] ^= 1;
                assert_eq!(receive(&changed, MAX_MESSAGE).await, WireError::Invalid);
            }
            let mut repeated = sent[..one].to_vec();
            repeated.extend_from_slice(&sent[..one]);
            assert_eq!(receive(&repeated, MAX_MESSAGE).await, WireError::Invalid);
            assert_eq!(receive(&sent[one..], MAX_MESSAGE).await, WireError::Invalid);
            assert_eq!(
                receive(&[0, 3, 1, 2, 3], MAX_MESSAGE).await,
                WireError::Invalid
            );
            Ok(())
        })
    }
}
