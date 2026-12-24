//! Someone with a valid key and a client of their own that follows no rules. A visitor speaks
//! the protocol directly and sends whatever a test wants.

use std::{
    net::Ipv4Addr,
    time::{Duration, Instant},
};

use rengine_collab::{
    change::{Change, Edit, Refusal, apply},
    link::Address,
    message::{
        Activity, Denial, Event, Hello, Invitation, Key, Person, Presence, Request, Resume, Role,
    },
    wire::{self, Packet, WireError, encode},
};
use rengine_core::{EntityUid, ProjectSnapshot, SceneEntity};
use tokio::net::TcpSocket;
use uuid::Uuid;

use super::{Outcome, PATIENCE, Party, line::Line, local};

/// One connection to a real room.
pub struct Visitor {
    line: Line,
    /// Every decrypted byte that arrived.
    pub heard: Vec<Vec<u8>>,
    pub events: Vec<Event>,
    /// First event that no test looked at yet.
    pub next: usize,
    pub over: bool,
    /// Longest wait for an answer. A very large edit takes longer without optimization.
    pub patience: Duration,
    pings: u64,
    pub me: Uuid,
    pub people: Vec<Person>,
    pub project: ProjectSnapshot,
}

impl Visitor {
    /// Encrypted connection without a hello.
    pub fn knock(address: &Address, key: &Key) -> Result<Self, WireError> {
        Self::knock_from(Ipv4Addr::LOCALHOST, address, key)
    }

    /// The same from another address of this computer, so the room can tell people apart.
    pub fn knock_from(from: Ipv4Addr, address: &Address, key: &Key) -> Result<Self, WireError> {
        let (address, key) = (address.clone(), key.clone());
        let open = async move || {
            let socket = TcpSocket::new_v4()?;
            socket.bind((from, 0).into())?;
            let mut stream = socket.connect(local(address.port)).await?;
            stream.set_nodelay(true)?;
            let sealed = wire::connect(&mut stream, &address.identity, &key).await?;
            Ok((stream, sealed))
        };
        Ok(Self {
            line: Line::run(open, encode(&Request::Ping(0)))?,
            heard: vec![],
            events: vec![],
            next: 0,
            over: false,
            patience: PATIENCE,
            pings: 0,
            me: Uuid::nil(),
            people: vec![],
            project: ProjectSnapshot::default(),
        })
    }

    /// Connect and introduce yourself, whatever the room answers.
    pub fn hello(address: &Address, key: &Key, own: Option<&Key>, name: &str) -> Outcome<Self> {
        let visitor = Self::knock(address, key)?;
        visitor.say(&hello(name, own))?;
        Ok(visitor)
    }

    /// Enter and receive everything up to now.
    pub fn enter(address: &Address, key: &Key, own: Option<&Key>, name: &str) -> Outcome<Self> {
        let mut visitor = Self::hello(address, key, own, name)?;
        visitor.until("the project", |e| matches!(e, Event::Live { .. }))?;
        visitor.news()?;
        Ok(visitor)
    }

    /// Enter again with a position in the history that the visitor claims to know, and the
    /// project at that position.
    pub fn resume(
        address: &Address,
        key: &Key,
        resume: Resume,
        project: ProjectSnapshot,
    ) -> Outcome<Self> {
        let mut visitor = Self::knock(address, key)?;
        visitor.project = project;
        visitor.say(&Request::Hello(Hello {
            name: "Again".into(),
            key: None,
            resume: Some(resume),
        }))?;
        visitor.until("the project", |e| matches!(e, Event::Live { .. }))?;
        Ok(visitor)
    }

    pub fn say(&self, request: &Request) -> Outcome {
        self.text(encode(request).ok_or("encode")?);
        Ok(())
    }
    /// Send any bytes as a message.
    pub fn text(&self, data: Vec<u8>) {
        self.line.send(Packet::Message(data));
    }
    /// Send bytes of a file, whether the room asked for them or not.
    pub fn send_file(&self, digest: [u8; 32], offset: u64, data: Vec<u8>) {
        self.line.send(Packet::File {
            digest,
            offset,
            data,
        });
    }
    /// Stop or continue reading, like a connection that cannot keep up.
    pub fn deafen(&self, deaf: bool) {
        self.line.deafen(deaf);
    }
    /// The room no longer accepts anything.
    pub fn broken(&self) -> bool {
        self.line.broken()
    }

    fn learn(&mut self, event: &Event) -> Outcome {
        match event {
            Event::Welcome(welcome) => {
                self.me = welcome.you;
                self.people.clone_from(&welcome.people);
            }
            Event::People(people) => self.people.clone_from(people),
            Event::Snapshot { project, .. } => self.project = (**project).clone(),
            Event::Commit(commit) => {
                let applied = apply(&mut self.project, &commit.edit.changes);
                applied.map_err(|why| format!("a commit does not fit: {why:?}"))?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Take one packet if there is one soon.
    pub fn listen(&mut self) -> Outcome {
        match self.line.receive(Duration::from_millis(50)) {
            Ok(Some(Packet::Message(data))) => {
                let event = serde_json::from_slice(&data)?;
                self.heard.push(data);
                self.learn(&event)?;
                self.events.push(event);
            }
            Ok(Some(Packet::File { data, .. })) => self.heard.push(data),
            Ok(None) => {}
            Err(_) => self.over = true,
        }
        Ok(())
    }

    /// Next event of a kind. Everything before it counts as read.
    pub fn until(&mut self, what: &str, wanted: impl Fn(&Event) -> bool) -> Outcome<Event> {
        let end = Instant::now() + self.patience;
        loop {
            while let Some(event) = self.events.get(self.next) {
                self.next += 1;
                if wanted(event) {
                    return Ok(event.clone());
                }
            }
            if self.over || Instant::now() > end {
                let last = self.events.iter().rev().take(3).collect::<Vec<_>>();
                let mut last = format!("{last:?}");
                last.truncate(last.floor_char_boundary(2000));
                return Err(format!("no {what}, the last events were {last}").into());
            }
            self.listen()?;
        }
    }

    /// Wait until an event arrived, however many others were read since. Pictures of people
    /// have no fixed place among the other messages.
    pub fn ever(&mut self, what: &str, wanted: impl Fn(&Event) -> bool) -> Outcome {
        let end = Instant::now() + self.patience;
        while !self.events.iter().any(&wanted) {
            if self.over || Instant::now() > end {
                return Err(format!("no {what}").into());
            }
            self.listen()?;
        }
        Ok(())
    }

    /// Everything unread. The room has handled all own requests before this returns, and
    /// everything it had to say up to then arrived.
    pub fn news(&mut self) -> Outcome<Vec<Event>> {
        let start = self.next;
        self.pings += 1;
        let ping = self.pings;
        self.say(&Request::Ping(ping))?;
        self.until(
            "answer to a ping",
            |e| matches!(e, Event::Pong(n) if *n == ping),
        )?;
        let news = self.events[start..self.next].iter();
        Ok(news
            .filter(|e| !matches!(e, Event::Pong(_)))
            .cloned()
            .collect())
    }

    /// Wait for the end of the connection. Returns the reason the room gave.
    pub fn end(&mut self) -> Outcome<Option<Denial>> {
        let end = Instant::now() + self.patience;
        while !self.over {
            if Instant::now() > end {
                return Err("the connection is still open".into());
            }
            self.listen()?;
        }
        Ok(self.events.iter().rev().find_map(|e| match e {
            Event::Denied(why) => Some(*why),
            _ => None,
        }))
    }

    /// The room sent nothing about itself.
    pub fn learned_nothing(&self) -> bool {
        let mut events = self.events.iter();
        events.all(|e| matches!(e, Event::Denied(_) | Event::Pong(0)))
    }

    pub fn submit(&self, changes: Vec<Change>) -> Outcome<Uuid> {
        let edit = Edit::new(changes);
        let id = edit.id;
        self.say(&Request::Submit(edit))?;
        Ok(id)
    }
    /// Submit and wait for the decision of the room. None means that it was accepted.
    pub fn attempt(&mut self, changes: Vec<Change>) -> Outcome<Option<Refusal>> {
        let edit = self.submit(changes)?;
        let answer = self.until("decision", |e| match e {
            Event::Commit(commit) => commit.edit.id == edit,
            Event::Refused { id, .. } => *id == edit,
            _ => false,
        })?;
        Ok(match answer {
            Event::Refused { why, .. } => Some(why),
            _ => None,
        })
    }

    /// Change of a color from the state this person knows.
    pub fn painted(&self, id: EntityUid, color: [f32; 3]) -> Outcome<Change> {
        let data = self.object(id)?.clone();
        Ok(change(&self.project, id, SceneEntity { color, ..data }))
    }
    pub fn moved(&self, id: EntityUid, x: f32) -> Outcome<Change> {
        let mut data = self.object(id)?.clone();
        data.transform.translation[0] = x;
        Ok(change(&self.project, id, data))
    }
    pub fn object(&self, id: EntityUid) -> Outcome<&SceneEntity> {
        let object = self.project.entities().get(&id);
        object.ok_or_else(|| "the object is missing".into())
    }
    pub fn person(&self, id: Uuid) -> Outcome<&Person> {
        let person = self.people.iter().find(|p| p.id == id);
        person.ok_or_else(|| "this person is not in the room".into())
    }

    /// Create an invitation. Only the owner can.
    pub fn invite(&mut self, role: Role, uses: u8) -> Outcome<Key> {
        let hours = 1;
        // An older list could still be unread.
        self.news()?;
        self.say(&Request::Invite { role, hours, uses })?;
        let list = self.until("invitation", |e| matches!(e, Event::Invitations(_)))?;
        let Event::Invitations(list) = list else {
            return Err("invitations".into());
        };
        Ok(list.last().ok_or("invitation")?.key.clone())
    }

    /// Invitations as the room has them now.
    pub fn invitations(&self) -> Vec<Invitation> {
        let lists = self.events.iter().rev().find_map(|e| match e {
            Event::Invitations(list) => Some(list.clone()),
            _ => None,
        });
        lists.unwrap_or_default()
    }
}

pub fn hello(name: &str, own: Option<&Key>) -> Request {
    Request::Hello(Hello {
        name: name.into(),
        key: own.cloned(),
        resume: None,
    })
}

pub fn change(project: &ProjectSnapshot, id: EntityUid, after: SceneEntity) -> Change {
    Change::Object {
        scene: project.active_scene().into(),
        id,
        before: project.entities().get(&id).cloned().map(Box::new),
        after: Some(Box::new(after)),
    }
}

/// The owner as a visitor who follows no rules either.
pub fn boss(party: &Party) -> Outcome<Visitor> {
    Visitor::enter(&party.address, &party.owner_key, None, "Samet")
}

/// New person with a key of their own.
pub fn guest(party: &Party, boss: &mut Visitor, role: Role, name: &str) -> Outcome<(Visitor, Key)> {
    let invite = boss.invite(role, 1)?;
    let own = Key::generate().ok_or("random")?;
    let visitor = Visitor::enter(&party.address, &invite, Some(&own), name)?;
    boss.news()?;
    Ok((visitor, own))
}

pub fn looking() -> Presence {
    Presence {
        scene: "Ana".into(),
        eye: [1., 2., 3.],
        target: [0.; 3],
        cursor: Some([4., 0., 5.]),
        selection: vec![],
        moving: vec![],
        activity: Activity::Looking,
        subject: None,
    }
}

pub const RED: [f32; 3] = [1., 0., 0.];
pub const BLUE: [f32; 3] = [0., 0., 1.];

pub fn refused(news: &[Event], edit: Uuid) -> Option<&Refusal> {
    news.iter().find_map(|e| match e {
        Event::Refused { id, why } if *id == edit => Some(why),
        _ => None,
    })
}
