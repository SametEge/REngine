//! Shared files of a room. Everybody can only offer files. The room asks for every part of
//! them, checks the content and decides what stays on its disk.

use std::{
    collections::BTreeMap,
    fs,
    time::{Duration, Instant},
};

use rengine_collab::{
    depot::{Depot, DepotError},
    message::{Checksum, Event, FILE_WINDOW, FileInfo, MAX_FILE, MAX_FILE_COUNT},
};
use uuid::Uuid;

use super::{Kept, Room, Visitor};
use crate::limits;

/// The edit that uses a new file follows after its upload. An unused file is safe this long.
pub(super) const GRACE: Duration = Duration::from_secs(600);

/// File on its way into the room.
pub(super) struct Upload {
    info: FileInfo,
    from: Uuid,
    /// First byte of this person. The ones before it are from an earlier attempt.
    start: u64,
    /// End of the part that the room asked for.
    end: u64,
    /// The same content from others, or under another identity.
    also: Vec<(FileInfo, Uuid)>,
    /// The bytes of the earlier attempt were wrong, so this one began from zero.
    second: bool,
}

/// The file is on the disk with its whole length.
pub(super) fn intact(depot: &Depot, info: &FileInfo) -> bool {
    let data = fs::metadata(depot.path(&info.digest));
    data.is_ok_and(|data| data.is_file() && data.len() == info.size)
}

impl Room {
    /// Bytes that belong to a request. None when the room does not have them.
    fn window(&self, digest: &Checksum, offset: u64) -> Option<u64> {
        let file = self.people.files.iter().find(|f| f.digest == *digest)?;
        let left = file.size.checked_sub(offset).filter(|left| *left > 0)?;
        Some(left.min(FILE_WINDOW))
    }

    /// Someone needs a part of a file.
    pub(super) fn fetch(&mut self, who: Uuid, digest: Checksum, offset: u64) {
        if self.window(&digest, offset).is_none() {
            return self.missing(who, &digest);
        }
        if let Some(guest) = self.guests.get(&who) {
            guest.link.outbox.file(digest, offset);
        }
    }

    /// Read a part of a file for someone. None after they heard that the room lost it.
    pub fn read(&mut self, visitor: Visitor, digest: &Checksum, offset: u64) -> Option<Vec<u8>> {
        let due = self.window(digest, offset);
        let data = self.depot.read(digest, offset).ok();
        // A shorter answer would leave them waiting for the rest.
        let data = data.filter(|data| due == Some(data.len() as u64));
        if data.is_none() && self.current(visitor) {
            self.missing(visitor.person, digest);
            self.keep_people(false);
        }
        data
    }

    fn missing(&mut self, who: Uuid, digest: &Checksum) {
        self.reply(who, &Event::Missing(*digest));
        self.check(digest);
    }

    /// Forget a file that is damaged on the disk of the room, so somebody can send it again.
    fn check(&mut self, digest: &Checksum) {
        let count = self.people.files.len();
        let depot = &self.depot;
        let files = &mut self.people.files;
        files.retain(|f| f.digest != *digest || intact(depot, f));
        if files.len() < count {
            let _ = fs::remove_file(self.depot.path(digest));
            self.announce_files();
        }
    }

    /// Tell everybody which files are left.
    fn announce_files(&mut self) {
        self.kept = Kept::No;
        self.publish(&Event::Files(self.people.files.clone()), None, |_| true);
    }

    /// Someone has a file that the project needs.
    pub(super) fn offer(&mut self, who: Uuid, info: FileInfo) {
        let digest = info.digest;
        self.check(&digest);
        if let Some(known) = self.people.files.iter().find(|f| f.id == info.id) {
            // The content behind an identity never changes.
            let same = (known.digest, known.size) == (digest, info.size);
            let answer = if same {
                Event::Stored(info)
            } else {
                Event::NoSpace(info)
            };
            return self.reply(who, &answer);
        }
        let entries = self.record.project.resources().values();
        let mut entries = entries.filter(|entry| entry.source == info.id);
        let mut others = self.people.files.iter().filter(|f| f.digest == digest);
        let fair = (1..=MAX_FILE).contains(&info.size)
            && entries.all(|entry| entry.digest == digest)
            && others.all(|f| f.size == info.size);
        if !fair {
            return self.reply(who, &Event::NoSpace(info));
        }
        if let Some(upload) = self.uploads.get_mut(&digest) {
            // The same bytes are on their way already.
            let offer = (info, who);
            if offer == (upload.info, upload.from) || upload.also.contains(&offer) {
                return;
            }
            if upload.also.len() < MAX_FILE_COUNT {
                upload.also.push(offer);
                return;
            }
            return self.reply(who, &Event::NoSpace(info));
        }
        if !self.make_space(info) {
            self.reply(who, &Event::NoSpace(info));
        } else if intact(&self.depot, &info) {
            self.stored(who, info);
        } else {
            self.request(who, info, vec![], false);
        }
    }

    /// Ask someone for the first missing part of a file.
    fn request(&mut self, from: Uuid, info: FileInfo, also: Vec<(FileInfo, Uuid)>, second: bool) {
        let digest = info.digest;
        let Ok(start) = self.depot.begin(digest, info.size) else {
            self.reply(from, &Event::NoSpace(info));
            return self.take_over(also);
        };
        let upload = Upload {
            info,
            from,
            start,
            end: start + FILE_WINDOW,
            also,
            second,
        };
        self.uploads.insert(digest, upload);
        let offset = start;
        self.reply(from, &Event::Want { digest, offset });
    }

    /// Others who have the same content get their turn.
    fn take_over(&mut self, also: Vec<(FileInfo, Uuid)>) {
        for (info, from) in also {
            self.offer(from, info);
        }
    }

    /// The room has the whole file.
    fn stored(&mut self, from: Uuid, info: FileInfo) {
        self.people.files.push(info);
        self.fresh.insert(info.id, Instant::now());
        self.kept = Kept::No;
        self.reply(from, &Event::Stored(info));
        self.publish(&Event::File(info), None, |_| true);
    }

    /// Bytes of a file arrived. Returns false when the room did not ask for them.
    pub fn part(&mut self, visitor: Visitor, digest: &Checksum, offset: u64, data: &[u8]) -> bool {
        let who = visitor.person;
        let from = self.uploads.get(digest).map(|upload| upload.from);
        if from != Some(who) || !self.current(visitor) {
            return false;
        }
        match self.depot.write(digest, offset, data) {
            Err(DepotError::Order) => return false,
            Ok(false) => {
                let have = offset + data.len() as u64;
                let upload = self.uploads.get_mut(digest);
                if let Some(upload) = upload.filter(|upload| have >= upload.end) {
                    upload.end = have + FILE_WINDOW;
                    let (digest, offset) = (*digest, have);
                    self.reply(who, &Event::Want { digest, offset });
                }
            }
            result => {
                if let Some(upload) = self.uploads.remove(digest) {
                    self.finish(upload, result.err());
                }
            }
        }
        self.keep_people(false);
        true
    }

    /// The last part of a file arrived, or none of it can be used.
    fn finish(&mut self, upload: Upload, error: Option<DepotError>) {
        let Upload {
            info,
            from,
            start,
            also,
            second,
            ..
        } = upload;
        match error {
            None => self.stored(from, info),
            // The first bytes can be from someone else, so this person starts again.
            Some(DepotError::Damaged) if start > 0 && !second => {
                return self.request(from, info, also, true);
            }
            Some(_) => self.reply(from, &Event::NoSpace(info)),
        }
        self.take_over(also);
    }

    /// Someone can no longer send. Others with the same content take over, and the bytes up
    /// to now stay for the next attempt.
    pub(super) fn drop_uploads(&mut self, who: Uuid) {
        let uploads = std::mem::take(&mut self.uploads).into_iter();
        let (gone, rest): (BTreeMap<_, _>, _) = uploads.partition(|(_, u)| u.from == who);
        self.uploads = rest;
        for upload in self.uploads.values_mut() {
            upload.also.retain(|(_, from)| *from != who);
        }
        if gone.is_empty() {
            return;
        }
        for (digest, mut upload) in gone {
            self.depot.release(&digest);
            upload.also.retain(|(_, from)| *from != who);
            self.take_over(upload.also);
        }
        self.depot.tidy();
    }

    /// Check the limits for one more file and drop files that nobody uses anymore.
    fn make_space(&mut self, info: FileInfo) -> bool {
        let fits = |room: &Self| {
            let coming = room.uploads.values().map(|upload| upload.info);
            limits::fits(
                room.people
                    .files
                    .iter()
                    .copied()
                    .chain(coming)
                    .chain([info]),
            )
        };
        if fits(self) {
            return true;
        }
        let used = limits::used_files(&self.record.project);
        let fresh = |file: &FileInfo| {
            let arrived = self.fresh.get(&file.id);
            arrived.is_some_and(|at| at.elapsed() < GRACE)
        };
        let files = std::mem::take(&mut self.people.files).into_iter();
        let (keep, gone): (Vec<_>, Vec<_>) = files.partition(|f| used.contains(&f.id) || fresh(f));
        self.people.files = keep;
        if gone.is_empty() {
            return false;
        }
        for file in gone {
            // The same content can be in use under another identity.
            if !self.people.files.iter().any(|f| f.digest == file.digest) {
                let _ = fs::remove_file(self.depot.path(&file.digest));
            }
        }
        self.announce_files();
        fits(self)
    }
}
