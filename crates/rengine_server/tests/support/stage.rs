//! A room that says exactly what a test wants. The real one only gets into some situations by
//! accident, for example when two messages arrive in an unlucky moment.

use std::{
    net::TcpListener,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use rengine_collab::{
    change::digest,
    link::{Address, Invite},
    message::{Event, FileInfo, Key, Person, Request, Role, Welcome},
    seat::Ticket,
    wire::{self, Identity, Packet, encode},
};
use rengine_core::ProjectSnapshot;
use uuid::Uuid;

use super::{Friend, Outcome, PATIENCE, line::Line, local};

/// Place where visitors knock.
pub struct Stage {
    listener: TcpListener,
    identity: Identity,
    pub invite: Invite,
    /// Identity that every visitor gets.
    pub guest: Uuid,
    pub epoch: Uuid,
}

impl Stage {
    pub fn open() -> Outcome<Self> {
        let listener = TcpListener::bind(local(0))?;
        listener.set_nonblocking(true)?;
        let identity = Identity::generate().ok_or("random")?;
        let address = Address {
            room: Uuid::new_v4(),
            identity: identity.public,
            hosts: vec!["127.0.0.1".into()],
            port: listener.local_addr()?.port(),
        };
        let key = Key::generate().ok_or("random")?;
        Ok(Self {
            listener,
            identity,
            invite: Invite { address, key },
            guest: Uuid::new_v4(),
            epoch: Uuid::new_v4(),
        })
    }

    /// A person with the usual client who has the invitation.
    pub fn friend(&self, name: &str, folder: PathBuf) -> Outcome<Friend> {
        let ticket = Ticket::new(self.invite.clone(), name.into()).ok_or("random")?;
        Friend::enter(ticket, folder)
    }

    /// Wait for the next visitor who has the invitation.
    pub fn admit(&self) -> Outcome<Act> {
        let listener = self.listener.try_clone()?;
        // On Windows a copy starts without this, and so would every connection it accepts.
        listener.set_nonblocking(true)?;
        let (identity, key) = (self.identity.clone(), self.invite.key.clone());
        let open = async move || {
            let listener = tokio::net::TcpListener::from_std(listener)?;
            loop {
                let (mut stream, _) = listener.accept().await?;
                stream.set_nodelay(true)?;
                // The usual client tries its own key first, which this room never saw.
                let secret = async |id: [u8; 16]| (id == key.id).then_some(key.secret);
                if let Ok((sealed, _)) = wire::accept(&mut stream, &identity, secret).await {
                    return Ok((stream, sealed));
                }
            }
        };
        Ok(Act {
            line: Line::run(open, encode(&Event::Pong(0)))?,
            said: vec![],
            next: 0,
        })
    }

    /// First answer to a hello.
    pub fn welcome(&self, role: Role, files: Vec<FileInfo>) -> Event {
        let person = |id, name: &str, color, role| Person {
            id,
            name: name.into(),
            color,
            role,
            online: true,
        };
        Event::Welcome(Box::new(Welcome {
            you: self.guest,
            name: "Stage".into(),
            epoch: self.epoch,
            people: vec![
                person(Uuid::new_v4(), "Samet", 0, Role::Owner),
                person(self.guest, "Guest", 1, role),
            ],
            files,
            flames: vec![],
            open_previews: true,
        }))
    }
}

/// The whole project at a position of the history.
pub fn snapshot(seq: u64, project: &ProjectSnapshot) -> Event {
    Event::Snapshot {
        seq,
        project: Box::new(project.clone()),
        settled: vec![],
    }
}

/// End of the history.
pub fn live(seq: u64, project: &ProjectSnapshot) -> Event {
    Event::Live {
        seq,
        digest: digest(project),
    }
}

/// One visitor in front of a [`Stage`].
pub struct Act {
    line: Line,
    /// Everything the visitor said, without signs of life.
    pub said: Vec<Request>,
    next: usize,
}

impl Act {
    pub fn say(&self, event: &Event) -> Outcome {
        let data = encode(event).ok_or("encode")?;
        self.line.send(Packet::Message(data));
        Ok(())
    }

    /// Send bytes of a file.
    pub fn send_file(&self, digest: [u8; 32], offset: u64, data: &[u8]) {
        self.line.send(Packet::File {
            digest,
            offset,
            data: data.to_vec(),
        });
    }

    /// Let the visitor go on for one frame, and read what they say.
    pub fn frame(&mut self, friend: &mut Friend) -> Outcome {
        friend.frame();
        while let Ok(Some(packet)) = self.line.receive(Duration::from_millis(1)) {
            let Packet::Message(data) = packet else {
                return Err("the visitor sent a file".into());
            };
            let request = serde_json::from_slice(&data)?;
            if !matches!(request, Request::Ping(_)) {
                self.said.push(request);
            }
        }
        Ok(())
    }

    /// Let the visitor go on for a while.
    pub fn listen(&mut self, friend: &mut Friend, time: Duration) -> Outcome {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.frame(friend)?;
            thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// Next request of a kind. Everything before it counts as read.
    pub fn until(
        &mut self,
        friend: &mut Friend,
        what: &str,
        wanted: impl Fn(&Request) -> bool,
    ) -> Outcome<Request> {
        let end = Instant::now() + PATIENCE;
        loop {
            while let Some(request) = self.said.get(self.next) {
                self.next += 1;
                if wanted(request) {
                    return Ok(request.clone());
                }
            }
            if Instant::now() > end {
                let phase = friend.seat.phase();
                return Err(format!("no {what} from a visitor in {phase:?}").into());
            }
            self.frame(friend)?;
        }
    }

    /// Requests that no test looked at yet.
    pub fn unread(&mut self) -> Vec<Request> {
        let start = std::mem::replace(&mut self.next, self.said.len());
        self.said[start..].to_vec()
    }
}
