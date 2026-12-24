//! What the panels show about the room.

use std::time::{SystemTime, UNIX_EPOCH};

use rengine_ui::room::{View, color};

use super::{sync::why, *};

fn percent(transfer: Transfer) -> Option<(u8, usize)> {
    (transfer.files > 0).then(|| (transfer.percent(), transfer.files))
}

impl Visit {
    /// Address for the links of the owner.
    fn address(&self, local: Option<&String>) -> Address {
        let mut address = self.seat.ticket().address.clone();
        let listen = self.listen.as_ref();
        let outside = listen.map(|l| &l.host).filter(|host| !host.is_empty());
        let network = listen.is_some_and(|listen| listen.network);
        let hosts = outside.into_iter().chain(local.filter(|_| network));
        let hosts: Vec<_> = hosts.cloned().collect();
        if !hosts.is_empty() {
            address.hosts = hosts;
        }
        address
    }

    fn links(&self, local: Option<&String>) -> Vec<Link> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let address = self.address(local);
        let usable = self.seat.invitations().iter();
        usable
            .filter(|invite| !invite.revoked && invite.uses > 0 && invite.expires > now)
            .map(|invite| Link {
                id: invite.key.id,
                text: Invite {
                    address: address.clone(),
                    key: invite.key.clone(),
                }
                .text(),
                role: invite.role,
                minutes: (invite.expires - now).div_ceil(60),
                uses: invite.uses,
            })
            .collect()
    }

    fn people(&self, scene: &str) -> Vec<Member> {
        let seat = &self.seat;
        let mut people: Vec<_> = seat
            .people()
            .iter()
            .map(|person| {
                let me = person.id == seat.me();
                let seen = if me {
                    self.picture.as_ref().map(|(_, own)| own)
                } else {
                    seat.seen().get(&person.id).map(|seen| &seen.presence)
                };
                let away = seen.filter(|seen| !me && seen.scene != scene);
                Member {
                    id: person.id,
                    name: person.name.clone(),
                    color: color(person.color),
                    role: person.role,
                    online: person.online,
                    me,
                    activity: seen.map(|seen| seen.activity).unwrap_or_default(),
                    subject: seen.and_then(|seen| seen.subject.clone()),
                    elsewhere: away.map(|seen| seen.scene.clone()),
                    proposal: seat.previews().get(&person.id).map_or(0, Vec::len),
                }
            })
            .collect();
        people.sort_by_key(|person| (!person.me, !person.online));
        people
    }

    fn card(&self, project: &ProjectSnapshot) -> Option<Card> {
        let (edit, conflicts) = self.refused.front()?;
        let first = conflicts.first()?;
        let me = self.seat.me();
        let mut foreign = self.recent.iter().filter(|entry| entry.who != me);
        let author = foreign.find(|entry| entry.targets.contains(&first.target));
        Some(Card {
            item: title(&first.target, &edit.changes, project),
            why: why(&first.clash),
            by: first.by.or(author.map(|entry| entry.who)),
            more: conflicts.len() - 1,
            behind: self.refused.len() - 1,
            // Others still need the item, or it is locked. Nobody can force that.
            replaceable: conflicts
                .iter()
                .any(|c| !matches!(c.clash, Clash::InUse | Clash::Locked)),
        })
    }
}

impl EditorSession {
    /// Describe the room for the next UI pass.
    pub(super) fn show_room(&mut self) {
        let index = &self.room.shelf.index;
        let editing = self.files.view.screen == Screen::Editor;
        let rooms = index.rooms.iter().map(|row| Known {
            id: row.id,
            name: row.name.clone(),
            hosting: row.listen.is_some(),
            role: row.role,
            open: editing && row.shows(&self.files.folder),
            waiting: row.waiting,
        });
        let mut view = View {
            rooms: rooms.collect(),
            own_name: index.name.clone(),
            reach: (&index.listen).into(),
            address: self.room.address.clone(),
            share_previews: index.share_previews,
            notice: self.room.notice.clone(),
            ..View::default()
        };
        if let Some(opening) = &self.room.opening {
            view.status = Status::Connecting;
            view.name.clone_from(&opening.title);
            view.hosting = opening.hosting;
        }
        if let Some(visit) = &self.room.visit {
            let seat = &visit.seat;
            view.status = match seat.phase() {
                _ if !visit.entered => Status::Connecting,
                Phase::Live => Status::Live,
                Phase::Connecting => Status::Connecting,
                _ => Status::Away,
            };
            view.trouble = match seat.phase() {
                Phase::Away(error) => Some(error.to_string()),
                // Everything is here, but the open work must not change below a request.
                Phase::Live if !visit.entered && (self.play.is_some() || self.studio.active()) => {
                    Some(BUSY.into())
                }
                Phase::Live if !visit.entered && self.export.exporting() => Some(RUNNING.into()),
                _ => None,
            };
            view.name.clone_from(&seat.ticket().title);
            view.hosting = visit.host.is_some();
            view.waiting = seat.waiting();
            view.downloads = percent(seat.downloads());
            view.uploads = percent(seat.uploads());
            if let Some(listen) = &visit.listen {
                view.reach = listen.into();
            }
            if visit.entered {
                view.role = Some(seat.role());
                view.people = visit.people(self.project.active_scene());
                view.recent = visit
                    .recent
                    .iter()
                    .map(|entry| Recent {
                        who: entry.who,
                        what: entry.what,
                        name: entry.name.clone(),
                        count: entry.count,
                        age: entry.at.elapsed().as_secs(),
                    })
                    .collect();
                view.links = visit.links(self.room.address.as_ref());
                let time = seat.latency().map(|time| time.as_millis());
                view.latency = time.and_then(|time| u32::try_from(time).ok());
                view.open_previews = seat.open_previews();
                view.card = visit.card(&self.project);
                view.following = visit.follow;
                view.peek = visit.peek;
            }
        }
        self.files.view.room = view;
    }
}
