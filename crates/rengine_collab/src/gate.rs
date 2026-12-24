//! What a guest takes from a room. A link can lead to a program that only pretends to be one,
//! and nothing that it sends may fill the memory or the disk of the guest.

use std::{collections::BTreeSet, slice};

use uuid::Uuid;

use crate::message::{
    Checksum, Event, FileInfo, MAX_FILE_COUNT, MAX_FILES, MAX_HELD, MAX_INVITES, MAX_PEOPLE,
    Person, label,
};

/// Longest name of a person or a project. A room keeps to fewer characters.
const MAX_NAME: usize = 64;
/// How often everything that fits into a room can change during one visit.
const TURNS: usize = 8;

/// Everything of one visit that could grow without an end.
#[derive(Default)]
pub(crate) struct Gate {
    /// Files that the room has.
    files: Vec<FileInfo>,
    /// People with a picture, with held objects and with a visible proposal.
    shown: [BTreeSet<Uuid>; 3],
    /// Files that the guest stored, and their size.
    stored: BTreeSet<Checksum>,
    bytes: u64,
}

impl Gate {
    /// The event with readable names. None when no room would send it.
    pub fn pass(&mut self, mut event: Event) -> Option<Event> {
        let fits = match &mut event {
            Event::Welcome(welcome) => {
                self.shown = Default::default();
                clean(&mut welcome.name);
                self.files.clear();
                meet(&mut welcome.people) && self.announce(&welcome.files)
            }
            Event::People(people) => meet(people),
            Event::File(info) => self.announce(slice::from_ref(info)),
            Event::Files(files) => {
                self.files.clear();
                self.announce(files)
            }
            Event::Presence { who, seen } => self.show(0, *who, seen.is_some()),
            Event::Held { who, objects } => {
                objects.len() <= MAX_HELD && self.show(1, *who, !objects.is_empty())
            }
            Event::Preview { who, changes } => self.show(2, *who, changes.is_some()),
            Event::Invitations(links) => links.len() <= MAX_INVITES,
            _ => true,
        };
        fits.then_some(event)
    }

    /// Whether the guest may store another file.
    pub fn store(&mut self, info: &FileInfo) -> bool {
        if self.stored.contains(&info.digest) {
            return true;
        }
        let bytes = self.bytes.saturating_add(info.size);
        let fits = self.stored.len() < TURNS * MAX_FILE_COUNT && bytes <= TURNS as u64 * MAX_FILES;
        if fits {
            self.stored.insert(info.digest);
            self.bytes = bytes;
        }
        fits
    }

    fn announce(&mut self, files: &[FileInfo]) -> bool {
        files.iter().all(|info| {
            if !self.files.contains(info) {
                self.files.push(*info);
            }
            self.files.len() <= MAX_FILE_COUNT
        })
    }

    fn show(&mut self, what: usize, who: Uuid, visible: bool) -> bool {
        let shown = &mut self.shown[what];
        if visible {
            shown.insert(who);
        } else {
            shown.remove(&who);
        }
        shown.len() <= MAX_PEOPLE
    }
}

fn meet(people: &mut [Person]) -> bool {
    people.iter_mut().for_each(|person| clean(&mut person.name));
    people.len() <= MAX_PEOPLE
}

fn clean(name: &mut String) {
    *name = label(name, MAX_NAME).unwrap_or_else(|| "?".into());
}
