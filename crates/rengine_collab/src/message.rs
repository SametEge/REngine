//! Everything that members of a room exchange. This list is complete on purpose: chats,
//! prompts, accounts, credits, keys of services and local paths have no field to travel in.

use rengine_core::{EntityUid, ProjectSnapshot, Transform};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::change::{Change, Edit, Refusal};

/// Version of the messages, the project data and the encryption together. Both sides must
/// use the same one. Raise it whenever a transmitted field changes.
pub use rengine_core::PROTOCOL_VERSION;
/// People connected at the same time.
pub const MAX_ONLINE: usize = 16;
/// People who can come back to a room.
pub const MAX_PEOPLE: usize = 64;
/// Invitations kept in a room, including used ones.
pub const MAX_INVITES: usize = 32;
/// Objects in one shared project, as in a project file.
pub const MAX_OBJECTS: usize = 50_000;
/// Largest message of the room and of people who can edit.
pub const MAX_MESSAGE: usize = 24 << 20;
/// Largest edit as a message. The room passes it on with its place in the history and its
/// author, and that has to fit into one message too.
pub const MAX_EDIT: usize = MAX_MESSAGE - (64 << 10);
/// Conflicts named in one answer. A large group that two people move at the same time does
/// not need a list of all its objects.
pub const MAX_CONFLICTS: usize = 256;
/// Largest message of a viewer.
pub const MAX_VIEWER_MESSAGE: usize = 64 << 10;
/// Largest shared file.
pub const MAX_FILE: u64 = 64 << 20;
/// Size of all shared files of a room together.
pub const MAX_FILES: u64 = 512 << 20;
/// Shared files of a room.
pub const MAX_FILE_COUNT: usize = 128;
/// Entries of the file catalog, and generated models, as in a project file.
pub const MAX_RESOURCES: usize = 32;
/// Bytes sent for one request of a file. The receiver asks again, so edits never wait
/// behind a whole model.
pub const FILE_WINDOW: u64 = 256 << 10;
/// Changes in a proposal shown to others.
pub const MAX_PREVIEW: usize = 256;
/// Encoded size of a proposal shown to others.
pub const MAX_PREVIEW_BYTES: usize = 1 << 20;
/// Selected objects shown to others.
pub const MAX_SELECTION: usize = 32;
/// Objects shown to others while they move.
pub const MAX_MOVING: usize = 64;
/// Objects that one person can hold.
pub const MAX_HELD: usize = 4096;

/// SHA-256 of a file or of a project.
pub type Checksum = [u8; 32];

/// What a person may do. The room checks this for every message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Look around, follow others and start a local test.
    Viewer,
    /// Change the project.
    Editor,
    /// Manage people and close the room.
    Owner,
}

/// One person of the room as everyone sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    /// Identity within this room only.
    pub id: Uuid,
    /// Display name chosen by the person.
    pub name: String,
    /// Index of the color of their selection and label.
    pub color: u8,
    /// Permissions.
    pub role: Role,
    /// Connected right now.
    pub online: bool,
}

/// Secret that identifies an invitation or a returning person to the room.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// Public name of the key.
    pub id: [u8; 16],
    /// Shared secret. It never travels over an unencrypted connection.
    pub secret: [u8; 32],
}

impl Key {
    /// New random key. None without a random source.
    pub fn generate() -> Option<Self> {
        let mut key = Self {
            id: [0; 16],
            secret: [0; 32],
        };
        getrandom::fill(&mut key.id).ok()?;
        getrandom::fill(&mut key.secret).ok()?;
        Some(key)
    }
}

/// Secrets never appear in logs.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(…)")
    }
}

/// Position in the history of a room, to continue after an interruption.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resume {
    /// History this position belongs to.
    pub epoch: Uuid,
    /// Last commit that arrived.
    pub seq: u64,
    /// Edits without an answer.
    pub waiting: Vec<Uuid>,
}

/// First message of a connection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    /// Wanted display name.
    pub name: String,
    /// Key for later visits, sent with an invitation.
    pub key: Option<Key>,
    /// State of a previous visit.
    pub resume: Option<Resume>,
}

/// State of an AI request. Its text and its provider stay with its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiStage {
    /// The model works on a request.
    Working,
    /// A proposal waits for the approval of its owner.
    Review,
}

/// What a person does right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Nothing in particular.
    #[default]
    Looking,
    /// Dragging objects.
    Moving,
    /// Changed something a moment ago.
    Editing,
    /// Adding a file.
    Importing,
    /// Testing the game on their own computer.
    Playing,
    /// Working with an AI account of their own.
    Ai(AiStage),
}

/// Short-lived picture of a person. It never grants a permission and is never stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Presence {
    /// Open scene.
    pub scene: String,
    /// Camera position.
    pub eye: [f32; 3],
    /// Point the camera looks at.
    pub target: [f32; 3],
    /// Surface below the pointer.
    pub cursor: Option<[f32; 3]>,
    /// Selected objects.
    pub selection: Vec<EntityUid>,
    /// Current poses of objects during a drag.
    pub moving: Vec<(EntityUid, Transform)>,
    /// Current activity.
    pub activity: Activity,
    /// Name of the object an AI request works on. Only people who may see previews get it.
    pub subject: Option<String>,
}

impl Presence {
    /// Check sizes and numbers before anyone draws them.
    pub fn valid(&self) -> bool {
        let point = |p: &[f32; 3]| p.iter().all(|v| (-200_000.0..=200_000.0).contains(v));
        point(&self.eye)
            && point(&self.target)
            && self.cursor.iter().all(point)
            && self.scene.chars().count() <= 48
            && self.selection.len() <= MAX_SELECTION
            && self.moving.len() <= MAX_MOVING
            && self.moving.iter().all(|(_, t)| t.validate().is_ok())
            && self.subject.iter().all(|s| honest(s))
    }
}

/// The name of an object that shows everything it contains. Many emoji consist of several
/// parts with an invisible joiner or style mark between them, so those are fine.
fn honest(name: &str) -> bool {
    let joins =
        |c: char| matches!(c, '\u{200d}' | '\u{fe0e}'..='\u{fe0f}' | '\u{e0020}'..='\u{e007f}');
    name.chars().count() <= 64
        && label(name, 64).is_some()
        && name.chars().all(|c| joins(c) || !hidden(c))
}

/// Name of an object for [`Presence::subject`], without characters that hide or reorder text.
pub fn subject(name: &str) -> Option<String> {
    if honest(name) {
        Some(name.into())
    } else {
        label(name, 64)
    }
}

/// Contents of a shared file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    /// Imported file. The catalog entry with this source describes it.
    Source,
    /// Generated model.
    Model,
    /// Generated model with a skeleton for the player.
    Character,
}

/// Announcement of a file. Its bytes are requested separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileInfo {
    /// Identity used by the project: a source or a generated model.
    pub id: EntityUid,
    /// Checksum of the content.
    pub digest: Checksum,
    /// Bytes.
    pub size: u64,
    /// Purpose.
    pub kind: FileKind,
}

/// Request to the room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Introduce yourself. Nothing else is accepted before it.
    Hello(Hello),
    /// Change the project.
    Submit(Edit),
    /// Replace your picture at the others.
    Presence(Presence),
    /// Hold objects during a drag. An empty list lets go. Repeat it once per second.
    Hold(Vec<EntityUid>),
    /// Show a proposal that waits for your approval, or clear it.
    Preview(Option<Vec<Change>>),
    /// Announce a file you can send.
    Offer(FileInfo),
    /// Ask for the next bytes of a file.
    Fetch {
        /// Content.
        digest: Checksum,
        /// First missing byte.
        offset: u64,
    },
    /// Create an invitation.
    Invite {
        /// Role of the people who use it.
        role: Role,
        /// Lifetime.
        hours: u32,
        /// People who can use it.
        uses: u8,
    },
    /// Withdraw an invitation. People who joined with it stay.
    Revoke([u8; 16]),
    /// Change the role of someone.
    Role {
        /// Person.
        person: Uuid,
        /// New role.
        role: Role,
    },
    /// Remove someone from the room.
    Remove(Uuid),
    /// Let viewers see AI previews.
    OpenPreviews(bool),
    /// Show that the connection is alive.
    Ping(u64),
    /// Leave on purpose.
    Leave,
}

/// Reason for ending a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Denial {
    /// The invitation is too old.
    Expired,
    /// The invitation was used by enough people.
    Used,
    /// The owner withdrew the invitation.
    Revoked,
    /// The owner removed this person.
    Removed,
    /// Too many people.
    Full,
    /// The owner closed the room.
    Closed,
    /// The same person connected again from another window.
    Replaced,
    /// Messages were too large, too many or not understood.
    Rejected,
    /// The connection was too slow to keep up. Connecting again continues where it stopped.
    Slow,
}

/// State of the room for someone who enters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Welcome {
    /// Your identity in this room.
    pub you: Uuid,
    /// Name of the project.
    pub name: String,
    /// Current history.
    pub epoch: Uuid,
    /// Everyone.
    pub people: Vec<Person>,
    /// Shared files.
    pub files: Vec<FileInfo>,
    /// Objects that flicker like a camp fire.
    pub flames: Vec<EntityUid>,
    /// Viewers see AI previews.
    pub open_previews: bool,
}

/// An edit that belongs to the project now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    /// Position in the history. There are no gaps.
    pub seq: u64,
    /// Person who made the edit.
    pub author: Uuid,
    /// The edit as every replica applies it.
    pub edit: Edit,
}

/// Invitation as the owner sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    /// Key of the link.
    pub key: Key,
    /// Role of the people who use it.
    pub role: Role,
    /// Seconds since 1970.
    pub expires: u64,
    /// People who can still use it.
    pub uses: u8,
    /// Withdrawn by the owner.
    pub revoked: bool,
}

/// Message from the room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    /// The connection ends.
    Denied(Denial),
    /// First message after a hello.
    Welcome(Box<Welcome>),
    /// Whole project, when the missing commits are no longer available.
    Snapshot {
        /// Last commit it contains.
        seq: u64,
        /// Content.
        project: Box<ProjectSnapshot>,
        /// Waiting edits that are part of it.
        settled: Vec<Uuid>,
    },
    /// Next edit of the project.
    Commit(Commit),
    /// Everything before this message is history. New edits are accepted from here on.
    Live {
        /// Last commit.
        seq: u64,
        /// Expected checksum of the project.
        digest: Checksum,
    },
    /// An edit was not applied.
    Refused {
        /// Edit.
        id: Uuid,
        /// Reason.
        why: Refusal,
    },
    /// Everyone, after any change.
    People(Vec<Person>),
    /// Current picture of someone, or None after they left.
    Presence {
        /// Person.
        who: Uuid,
        /// Picture.
        seen: Option<Presence>,
    },
    /// Objects someone holds now.
    Held {
        /// Person.
        who: Uuid,
        /// Complete list.
        objects: Vec<EntityUid>,
    },
    /// Someone else already holds one of the objects.
    HoldRefused {
        /// Person who holds it.
        by: Uuid,
    },
    /// Proposal of someone, or None after they applied or dismissed it.
    Preview {
        /// Person.
        who: Uuid,
        /// Suggested changes.
        changes: Option<Vec<Change>>,
    },
    /// Viewers see AI previews.
    OpenPreviews(bool),
    /// New shared file.
    File(FileInfo),
    /// All shared files, after the room dropped some of them.
    Files(Vec<FileInfo>),
    /// The room does not have a file you asked for.
    Missing(Checksum),
    /// The room needs bytes of a file you offered.
    Want {
        /// Content.
        digest: Checksum,
        /// First missing byte.
        offset: u64,
    },
    /// The room has the whole file you offered.
    Stored(FileInfo),
    /// The room has no space for a file you offered.
    NoSpace(FileInfo),
    /// All invitations. Only the owner gets them.
    Invitations(Vec<Invitation>),
    /// Answer to a ping.
    Pong(u64),
}

/// Characters that leave no mark on the screen or change the order of the text around them.
/// They could make one name look like another one.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d159}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// Clean up a name for display, or None when nothing readable is left. Characters that hide
/// or reorder text disappear, because they could imitate another person. Any other gap
/// becomes one space, and a long name ends early.
pub fn label(text: &str, max: usize) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| c.is_whitespace() || !hidden(*c))
        .collect();
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(max).collect();
    let short = short.trim_end();
    (!short.is_empty()).then(|| short.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_shows_everything_that_makes_it_different() {
        assert_eq!(label("  Deniz ", 24).as_deref(), Some("Deniz"));
        assert_eq!(
            label("Two\nlines\u{a0}\u{3000} here", 24).as_deref(),
            Some("Two lines here")
        );
        for c in [
            '\u{ad}',
            '\u{34f}',
            '\u{61c}',
            '\u{115f}',
            '\u{180e}',
            '\u{200b}',
            '\u{202e}',
            '\u{2066}',
            '\u{2800}',
            '\u{3164}',
            '\u{fe0f}',
            '\u{feff}',
            '\u{e0061}',
            '\u{7}',
        ] {
            assert_eq!(
                label(&format!("Sam{c}et"), 24).as_deref(),
                Some("Samet"),
                "{c:?}"
            );
            assert_eq!(label(&c.to_string(), 24), None);
        }
        assert_eq!(label("", 24), None);
        assert_eq!(label(" \t\u{2003}", 24), None);
        assert_eq!(label(&"x".repeat(300), 24), Some("x".repeat(24)));
        // The cut can end in a gap, and that would not show either.
        assert_eq!(label("Ali Veli", 4).as_deref(), Some("Ali"));
        // Letters of other languages are no trick.
        for name in ["Çağla Öz", "Ĳsbrand", "Нина", "美咲", "عمر"] {
            assert_eq!(label(name, 24).as_deref(), Some(name));
        }
    }

    #[test]
    fn a_picture_is_checked_before_anyone_draws_it() {
        let plain = Presence {
            scene: "Camp".into(),
            eye: [1.; 3],
            target: [0.; 3],
            cursor: None,
            selection: vec![],
            moving: vec![],
            activity: Activity::Ai(AiStage::Working),
            subject: None,
        };
        let with = |change: &dyn Fn(&mut Presence)| {
            let mut picture = plain.clone();
            change(&mut picture);
            picture.valid()
        };
        assert!(plain.valid());
        // The farmer is three characters and one of them has no width. The heart has a mark
        // for its style, and the flag ends with invisible letters.
        let wales = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}";
        for name in [
            "Farmer \u{1f469}\u{200d}\u{1f33e}",
            "\u{2764}\u{fe0f}",
            wales,
            " Hut ",
        ] {
            assert!(with(&|p| p.subject = Some(name.into())), "{name:?}");
            assert_eq!(subject(name).as_deref(), Some(name));
        }
        for (bad, clean) in [
            ("", None),
            ("  ", None),
            ("\u{200d}", None),
            ("Two\nlines", Some("Two lines")),
            ("Hut\u{202e}", Some("Hut")),
            (&"x".repeat(65), Some("x".repeat(64).as_str())),
        ] {
            assert!(!with(&|p| p.subject = Some(bad.into())), "{bad:?}");
            assert_eq!(subject(bad).as_deref(), clean);
        }
        assert!(!with(&|p| p.eye[1] = f32::NAN));
        assert!(!with(&|p| p.cursor = Some([f32::INFINITY; 3])));
        assert!(!with(&|p| p.scene = "x".repeat(49)));
        let id = EntityUid::generate();
        assert!(!with(&|p| p.selection = vec![id; MAX_SELECTION + 1]));
        let place = Transform {
            translation: [0.; 3],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        };
        assert!(with(&|p| p.moving = vec![(id, place); MAX_MOVING]));
        assert!(!with(&|p| p.moving = vec![(id, place); MAX_MOVING + 1]));
        let flat = Transform {
            scale: [0.; 3],
            ..place
        };
        assert!(!with(&|p| p.moving = vec![(id, flat)]));
    }
}
