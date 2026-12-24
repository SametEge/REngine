//! Rooms this computer can go back to. Each one has a private folder in the profile with
//! the own key, edits that did not arrive yet and the downloaded files.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use rengine_collab::{
    message::{Resume, Role},
    seat::Ticket,
};
use rengine_core::ProjectSnapshot;
use rengine_ui::room::Reach;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use super::keeper::{Done, Job, Keeper};
use crate::projects::atomic;

/// Pause between two copies of edits that did not arrive yet.
const SOON: Duration = Duration::from_secs(2);
/// Pause between two copies while everything arrives.
const LATER: Duration = Duration::from_secs(30);

/// How others reach a room on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Listen {
    pub network: bool,
    pub host: String,
    pub port: u16,
}

impl From<&Listen> for Reach {
    fn from(v: &Listen) -> Self {
        Self {
            network: v.network,
            host: v.host.clone(),
            port: v.port,
        }
    }
}

/// One room without its keys and its project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Row {
    pub id: Uuid,
    pub name: String,
    pub role: Role,
    /// Local copy of the project. Empty for a guest who never saw it.
    pub folder: PathBuf,
    /// The room runs on this computer.
    #[serde(default)]
    pub listen: Option<Listen>,
    #[serde(default)]
    pub waiting: usize,
}

impl Row {
    /// This folder is the local copy.
    pub fn shows(&self, folder: &Path) -> bool {
        !folder.as_os_str().is_empty() && self.folder == folder
    }
}

/// Everything about rooms that is not a secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Index {
    /// Last used display name.
    pub name: String,
    pub listen: Listen,
    /// Show own AI proposals before approval.
    pub share_previews: bool,
    /// Last used first.
    pub rooms: Vec<Row>,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            name: String::new(),
            listen: Listen {
                port: rengine_server::PORT,
                ..Listen::default()
            },
            share_previews: true,
            rooms: vec![],
        }
    }
}

fn load<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub(super) fn store(path: &Path, value: &impl Serialize) -> bool {
    let Ok(data) = serde_json::to_vec(value) else {
        return false;
    };
    let folder = path.parent().map(fs::create_dir_all);
    folder.is_some_and(|made| made.is_ok()) && atomic(path, &data, true).is_ok()
}

/// The list with the changes of this window. Everything else of it stays as another window
/// of the editor left it.
fn merged(mut ours: Vec<Row>, stored: Vec<Row>, touched: &BTreeSet<Uuid>) -> Vec<Row> {
    ours.retain(|row| touched.contains(&row.id));
    ours.extend(stored.into_iter().filter(|row| !touched.contains(&row.id)));
    ours
}

/// Write the list of rooms.
pub(super) fn keep_index(path: &Path, mut index: Index, touched: &BTreeSet<Uuid>) -> bool {
    // Two windows that write in the same moment would lose the rooms of one of them.
    let lock = path.parent().and_then(|folder| {
        fs::create_dir_all(folder).ok()?;
        let lock = fs::File::create(folder.join("rooms.lock")).ok()?;
        (0..40)
            .any(|_| {
                let free = lock.try_lock().is_ok();
                if !free {
                    std::thread::sleep(Duration::from_millis(25));
                }
                free
            })
            .then_some(lock)
    });
    if let Some(stored) = load::<Index>(path) {
        index.rooms = merged(index.rooms, stored.rooms, touched);
    }
    let stored = store(path, &index);
    drop(lock);
    stored
}

/// Rooms below the profile folder.
#[derive(Default)]
pub(super) struct Shelf {
    root: PathBuf,
    pub index: Index,
    /// Rooms that this window changed or forgot since it was opened.
    touched: BTreeSet<Uuid>,
    keeper: Keeper,
}

impl Shelf {
    pub fn open(root: &Path) -> Self {
        let root = root.join("rooms");
        let index = load(&root.join("rooms.json")).unwrap_or_default();
        Self {
            root,
            index,
            touched: BTreeSet::new(),
            keeper: Keeper::default(),
        }
    }
    /// Take in the rooms that another window of the editor opened or forgot.
    pub fn refresh(&mut self) {
        if let Some(stored) = load::<Index>(&self.root.join("rooms.json")) {
            let ours = std::mem::take(&mut self.index.rooms);
            self.index.rooms = merged(ours, stored.rooms, &self.touched);
        }
    }
    /// Nothing can be stored before the editor knows its profile folder.
    pub fn ready(&self) -> bool {
        !self.root.as_os_str().is_empty()
    }
    /// Write the list.
    pub fn save(&mut self) {
        let list = Box::new((self.index.clone(), self.touched.clone()));
        self.send(Job::Index(self.root.join("rooms.json"), list));
    }
    pub fn row(&self, id: Uuid) -> Option<&Row> {
        self.index.rooms.iter().find(|row| row.id == id)
    }
    /// Put a room to the top of the list.
    pub fn remember(&mut self, row: Row) {
        self.touched.insert(row.id);
        self.index.rooms.retain(|old| old.id != row.id);
        self.index.rooms.insert(0, row);
        self.save();
    }
    /// Note how a visit ended. False for a room that is not in the list.
    pub fn left(&mut self, id: Uuid, role: Role, waiting: usize) -> bool {
        let Some(row) = self.index.rooms.iter_mut().find(|row| row.id == id) else {
            return false;
        };
        (row.role, row.waiting) = (role, waiting);
        self.touched.insert(id);
        self.save();
        true
    }
    pub fn place(&self, id: Uuid) -> Place {
        Place::below(&self.root, &id.to_string())
    }
    /// Delete the keys and files of a room. The local copy of the project stays.
    pub fn forget(&mut self, id: Uuid) {
        self.touched.insert(id);
        self.index.rooms.retain(|row| row.id != id);
        self.save();
        self.send(Job::Forget(self.place(id)));
    }

    /// Do slow work after everything before it.
    pub fn send(&mut self, job: Job) {
        if self.ready() {
            self.keeper.send(job);
        }
    }
    /// Slow work is not done yet.
    pub fn busy(&self) -> bool {
        self.keeper.busy()
    }
    /// Next outcome of slow work.
    pub fn poll(&mut self) -> Option<Done> {
        self.keeper.poll()
    }
    /// The same, but wait for it.
    pub fn wait(&mut self) -> Option<Done> {
        self.keeper.wait()
    }
}

/// Folder of one room.
#[derive(Clone, Debug, Default)]
pub(super) struct Place {
    pub folder: PathBuf,
}

impl Place {
    pub fn below(root: &Path, name: &str) -> Self {
        Self {
            folder: root.join(name),
        }
    }
    /// Data of a room that runs here.
    pub fn room(&self) -> PathBuf {
        self.folder.join("room")
    }
    /// Files that arrived from the room.
    pub fn files(&self) -> PathBuf {
        self.folder.join("files")
    }
    pub fn ticket(&self) -> Option<Ticket> {
        load(&self.folder.join("visit.json"))
    }
    pub fn keep_ticket(&self, ticket: &Ticket) -> bool {
        store(&self.folder.join("visit.json"), ticket)
    }
    /// Project file on this computer as it was when it last matched the room.
    pub fn base(&self) -> Option<ProjectSnapshot> {
        load(&self.folder.join("base.json"))
    }
    pub fn keep_base(&self, project: &ProjectSnapshot) -> bool {
        store(&self.folder.join("base.json"), project)
    }
    /// Delete everything. Another program can hold a file for a moment.
    pub fn remove(&self) -> bool {
        (0..4).any(|attempt| {
            std::thread::sleep(Duration::from_millis(attempt * 100));
            !self.folder.exists() || fs::remove_dir_all(&self.folder).is_ok()
        })
    }
}

/// Decides when the way back is worth another copy.
#[derive(Default)]
pub(super) struct Saver {
    last: Option<(Instant, Option<Resume>, Role)>,
}

impl Saver {
    /// Enough happened since the last copy.
    pub fn due(&mut self, ticket: &Ticket, now: Instant) -> bool {
        let state = ticket.replica.resume();
        if let Some((at, saved, role)) = &self.last {
            let urgent = *role != ticket.role
                || saved.as_ref().map(|s| &s.waiting) != state.as_ref().map(|s| &s.waiting);
            let pause = if urgent { SOON } else { LATER };
            if *saved == state && *role == ticket.role || now.duration_since(*at) < pause {
                return false;
            }
        }
        self.last = Some((now, state, ticket.role));
        true
    }
}

/// Folder name for a project of someone else. The name comes from another computer, so
/// nothing in it may point to a place outside.
pub(super) fn safe_name(title: &str) -> String {
    let name: String = title
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')'))
        .take(40)
        .collect();
    let name = name.trim().to_owned();
    // Windows keeps these names for devices.
    let device = name.len() == 4 && name.ends_with(|c: char| c.is_ascii_digit());
    let stem = if device { &name[..3] } else { &name };
    let reserved = ["con", "prn", "aux", "nul", "com", "lpt"];
    let reserved = reserved.iter().any(|word| stem.eq_ignore_ascii_case(word));
    if rengine_game::project::valid_name(&name) && !reserved {
        name
    } else {
        "Room".into()
    }
}

/// First free folder for a local copy.
pub(super) fn free_folder(parent: &Path, title: &str) -> PathBuf {
    let name = safe_name(title);
    let first = parent.join(&name);
    if !first.exists() {
        return first;
    }
    (2..1000)
        .map(|n| parent.join(format!("{name} {n}")))
        .find(|folder| !folder.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rengine_collab::{link::Address, message::Key};

    type Test = Result<(), Box<dyn std::error::Error>>;

    fn ticket() -> Result<Ticket, &'static str> {
        let address = Address {
            room: Uuid::new_v4(),
            identity: [7; 32],
            hosts: vec!["127.0.0.1".into()],
            port: 47_800,
        };
        let key = Key::generate().ok_or("random")?;
        let project = ProjectSnapshot::default();
        Ok(Ticket::owner(
            address,
            key,
            "Samet".into(),
            "Camp".into(),
            project,
        ))
    }

    #[test]
    fn a_room_name_from_another_computer_cannot_leave_the_project_folder() {
        for (title, name) in [
            ("Kamp Ateşi", "Kamp Ateşi"),
            ("..\\..\\Windows", "Windows"),
            ("C:/Users/x", "CUsersx"),
            ("con", "Room"),
            ("LPT1", "Room"),
            ("Con Air", "Con Air"),
            ("  .  ", "Room"),
            ("", "Room"),
            ("a\0b\nc", "abc"),
        ] {
            assert_eq!(safe_name(title), name, "{title:?}");
        }
        assert!(safe_name(&"ş".repeat(300)).chars().count() <= 40);
    }

    #[test]
    fn the_way_back_survives_a_restart() -> Test {
        let dir = tempfile::tempdir()?;
        let mut shelf = Shelf::open(dir.path());
        assert!(shelf.index.share_previews && shelf.index.rooms.is_empty());
        let mut ticket = ticket()?;
        let id = ticket.address.room;
        let row = Row {
            id,
            name: "Camp".into(),
            role: Role::Owner,
            folder: dir.path().join("Camp"),
            listen: Some(Listen::default()),
            waiting: 0,
        };
        shelf.remember(row.clone());
        shelf.send(Job::Ticket(shelf.place(id), Box::new(ticket.clone())));
        ticket.title = "Newer".into();
        shelf.send(Job::Ticket(shelf.place(id), Box::new(ticket.clone())));
        // The editor closes while everything is still in the queue.
        drop(shelf);
        let shelf = Shelf::open(dir.path());
        assert_eq!(shelf.row(id), Some(&row));
        let back = shelf.place(id).ticket().ok_or("no ticket")?;
        assert_eq!(back, ticket);
        // The list shows rooms without their keys.
        let list = fs::read_to_string(dir.path().join("rooms/rooms.json"))?;
        assert!(!list.contains("secret") && !list.contains("keys"));
        Ok(())
    }

    #[test]
    fn two_windows_keep_each_others_rooms_in_the_list() -> Test {
        let dir = tempfile::tempdir()?;
        let row = |name: &str| Row {
            id: Uuid::new_v4(),
            name: name.into(),
            role: Role::Editor,
            folder: PathBuf::new(),
            listen: None,
            waiting: 0,
        };
        let [old, gone, first, second] = ["Old", "Gone", "First", "Second"].map(row);
        let mut shelf = Shelf::open(dir.path());
        shelf.remember(old.clone());
        shelf.remember(gone.clone());
        drop(shelf);
        let (mut a, mut b) = (Shelf::open(dir.path()), Shelf::open(dir.path()));
        a.remember(first.clone());
        a.forget(gone.id);
        while a.wait().is_some() {}
        // This window still has the forgotten room in memory and never heard of the new one.
        assert!(b.row(gone.id).is_some() && b.row(first.id).is_none());
        b.remember(second.clone());
        assert!(b.left(old.id, Role::Viewer, 2) && !b.left(first.id, Role::Viewer, 2));
        while b.wait().is_some() {}
        a.save();
        drop((a, b));
        let shelf = Shelf::open(dir.path());
        let names: BTreeSet<_> = shelf.index.rooms.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, BTreeSet::from(["First", "Old", "Second"]));
        let old = shelf.row(old.id).ok_or("no room")?;
        assert_eq!((old.role, old.waiting), (Role::Viewer, 2));
        Ok(())
    }

    #[test]
    fn forgetting_a_room_removes_its_key_but_not_the_project() -> Test {
        let dir = tempfile::tempdir()?;
        let copy = dir.path().join("Camp");
        fs::create_dir(&copy)?;
        let mut shelf = Shelf::open(dir.path());
        let ticket = ticket()?;
        let id = ticket.address.room;
        shelf.remember(Row {
            id,
            name: "Camp".into(),
            role: Role::Editor,
            folder: copy.clone(),
            listen: None,
            waiting: 3,
        });
        let place = shelf.place(id);
        assert!(place.keep_ticket(&ticket));
        assert!(place.keep_base(&ProjectSnapshot::default()) && place.base().is_some());
        shelf.forget(id);
        assert!(shelf.row(id).is_none());
        drop(shelf);
        assert!(!place.folder.exists() && copy.exists());
        assert!(Shelf::open(dir.path()).row(id).is_none());
        Ok(())
    }

    #[test]
    fn the_way_back_is_copied_soon_after_a_change_and_not_without_one() -> Test {
        let mut ticket = ticket()?;
        let mut saver = Saver::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(saver.due(&ticket, at(0)));
        assert!(!saver.due(&ticket, at(100)));
        ticket.role = Role::Viewer;
        assert!(!saver.due(&ticket, at(1)) && saver.due(&ticket, at(3)));
        assert!(!saver.due(&ticket, at(200)));
        Ok(())
    }

    #[test]
    fn nothing_is_written_without_a_profile_folder() {
        let mut shelf = Shelf::default();
        shelf.save();
        assert!(!shelf.ready() && !shelf.busy());
    }

    #[test]
    fn a_new_copy_never_uses_a_folder_that_exists() -> Test {
        let dir = tempfile::tempdir()?;
        assert_eq!(free_folder(dir.path(), "Camp"), dir.path().join("Camp"));
        fs::create_dir(dir.path().join("Camp"))?;
        assert_eq!(free_folder(dir.path(), "Camp"), dir.path().join("Camp 2"));
        Ok(())
    }
}
