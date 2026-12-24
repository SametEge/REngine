//! Shared editing: the state of a room as the editor shows it, and what a person can do there.

use egui::{Color32, FontId, Painter, Pos2, Rect, RichText, TextStyle, Ui, Vec2, vec2};
pub use rengine_collab::message::{Activity, AiStage, Role};
use uuid::Uuid;

use crate::{
    Notice,
    controls::{CYAN, INSET, theme, tr},
};

mod dialog;
mod overlay;
pub(crate) use dialog::closing;
pub(crate) use overlay::button_width;

/// Connection of the open project to a room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// The project is only open on this computer.
    #[default]
    Alone,
    /// First connection, or everything is on its way.
    Connecting,
    /// Everyone sees every edit.
    Live,
    /// Edits wait for the next connection.
    Away,
}

/// Somebody who belongs to the room.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    /// Identity within the room.
    pub id: Uuid,
    /// Display name.
    pub name: String,
    /// Color of selections and labels.
    pub color: Color32,
    /// Permissions.
    pub role: Role,
    /// Connected right now.
    pub online: bool,
    /// This is the person at this computer.
    pub me: bool,
    /// Current activity.
    pub activity: Activity,
    /// Object an AI request works on.
    pub subject: Option<String>,
    /// Open scene, when it is another one than here.
    pub elsewhere: Option<String>,
    /// Changes in a visible proposal that waits for approval.
    pub proposal: usize,
}

/// Kind of an edit in the list of latest changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// New objects.
    Added,
    /// Removed objects.
    Deleted,
    /// Other position, rotation or size.
    Moved,
    /// Other properties.
    Changed,
    /// Sun of a scene.
    Light,
    /// Entry of the file library.
    File,
    /// Named scene.
    Scene,
    /// Start scene or keyboard layout.
    Settings,
}

/// One edit of someone.
#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    /// Author.
    pub who: Uuid,
    /// Kind.
    pub what: What,
    /// Name of the first affected item.
    pub name: String,
    /// Affected items.
    pub count: usize,
    /// Age in seconds.
    pub age: u64,
}

/// An own edit that did not fit the work of someone else.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// Name of the first affected item.
    pub item: String,
    /// Reason.
    pub why: Why,
    /// Person behind the newer change.
    pub by: Option<Uuid>,
    /// Other affected items of the same edit.
    pub more: usize,
    /// More refused edits wait behind this one.
    pub behind: usize,
    /// The own edit can replace the newer one.
    pub replaceable: bool,
}

/// Reason of a [`Card`].
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// The same fields changed.
    Fields(Vec<String>),
    /// The item was deleted.
    Gone,
    /// The item exists already.
    Exists,
    /// Something else uses the item.
    InUse,
    /// The object is locked.
    Locked,
}

/// Invitation of the owner.
#[derive(Clone, PartialEq)]
pub struct Link {
    /// Public name of its key.
    pub id: [u8; 16],
    /// Text to send. As private as a password.
    pub text: String,
    /// Role of the people who use it.
    pub role: Role,
    /// Remaining minutes.
    pub minutes: u64,
    /// People who can still use it.
    pub uses: u8,
}

/// Room this computer can go back to.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    /// Room.
    pub id: Uuid,
    /// Name of the project.
    pub name: String,
    /// The room runs on this computer.
    pub hosting: bool,
    /// Last known permissions.
    pub role: Role,
    /// The open project belongs to it.
    pub open: bool,
    /// Edits that did not arrive yet.
    pub waiting: usize,
}

/// How others reach a room on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Accept other computers of the same network, or only this computer.
    pub network: bool,
    /// Address that friends use instead of the one in this network.
    pub host: String,
    /// TCP port.
    pub port: u16,
}

/// Room of the open project for one UI pass.
#[derive(Default)]
pub struct View {
    /// Connection.
    pub status: Status,
    /// Name of the project in the room.
    pub name: String,
    /// The room runs in this editor and ends with it.
    pub hosting: bool,
    /// Own permissions.
    pub role: Option<Role>,
    /// Everyone, this person first.
    pub people: Vec<Member>,
    /// Newest first.
    pub recent: Vec<Recent>,
    /// Usable invitations of the owner.
    pub links: Vec<Link>,
    /// Rooms to go back to.
    pub rooms: Vec<Known>,
    /// Last used display name.
    pub own_name: String,
    /// Last used settings for a new room, or those of the open one.
    pub reach: Reach,
    /// Address of this computer in its network.
    pub address: Option<String>,
    /// Edits that did not arrive yet.
    pub waiting: usize,
    /// Round trip in milliseconds.
    pub latency: Option<u32>,
    /// Percent and number of files on their way to this computer.
    pub downloads: Option<(u8, usize)>,
    /// Percent and number of files on their way to the room.
    pub uploads: Option<(u8, usize)>,
    /// Viewers see AI proposals.
    pub open_previews: bool,
    /// Others see the own AI proposals before approval.
    pub share_previews: bool,
    /// Refused edit that waits for a decision.
    pub card: Option<Card>,
    /// Person whose view this editor follows.
    pub following: Option<Uuid>,
    /// Person whose proposal is visible in the scene.
    pub peek: Option<Uuid>,
    /// Feedback of the room dialog.
    pub notice: Option<Notice>,
    /// Why the last attempt to connect failed.
    pub trouble: Option<String>,
}

impl View {
    /// Someone else can lose their connection when this editor closes the room.
    pub fn guests(&self) -> usize {
        let present = self.people.iter().filter(|p| p.online && !p.me).count();
        if self.hosting { present } else { 0 }
    }
    /// This person can look around but not change anything.
    pub fn view_only(&self) -> bool {
        self.status != Status::Alone && self.role == Some(Role::Viewer)
    }
    /// One person.
    pub fn person(&self, id: Uuid) -> Option<&Member> {
        self.people.iter().find(|p| p.id == id)
    }
    /// Everyone who is connected, including this person.
    pub fn online(&self) -> impl Iterator<Item = &Member> {
        self.people.iter().filter(|p| p.online)
    }
}

/// What a person wants to do with a room.
#[derive(Clone, PartialEq)]
pub enum Command {
    /// Share the open project under this name.
    Open(String, Reach),
    /// Use an invitation.
    Join {
        /// Text of the link.
        link: String,
        /// Own name.
        name: String,
    },
    /// Go back to a room.
    Return(Uuid),
    /// Forget a room and its private key. The project stays.
    Forget(Uuid),
    /// Create an invitation.
    Invite {
        /// Role of the people who use it.
        role: Role,
        /// Lifetime.
        hours: u32,
        /// People who can use it.
        uses: u8,
    },
    /// Withdraw an invitation.
    Revoke([u8; 16]),
    /// Change permissions.
    Role(Uuid, Role),
    /// Remove someone.
    Remove(Uuid),
    /// Let viewers see AI proposals.
    OpenPreviews(bool),
    /// Show own AI proposals before approval.
    SharePreviews(bool),
    /// Connect now instead of after the pause.
    Retry,
    /// Leave, and close the room if it runs here.
    Leave,
    /// Move the camera to someone.
    Visit(Uuid),
    /// Keep the camera with someone, or stop.
    Follow(Option<Uuid>),
    /// Show or hide the proposal of someone in the scene.
    Peek(Option<Uuid>),
    /// Put the refused edit through, or drop it.
    Settle(bool),
    /// Close the feedback.
    Dismiss,
}

/// Colors that stay apart from each other and from the axes and accents of the editor.
const COLORS: [Color32; 12] = [
    Color32::from_rgb(255, 176, 72),
    Color32::from_rgb(190, 140, 255),
    Color32::from_rgb(96, 214, 150),
    Color32::from_rgb(255, 122, 178),
    Color32::from_rgb(88, 170, 255),
    Color32::from_rgb(238, 222, 92),
    Color32::from_rgb(255, 128, 98),
    Color32::from_rgb(92, 222, 214),
    Color32::from_rgb(214, 160, 120),
    Color32::from_rgb(168, 210, 92),
    Color32::from_rgb(222, 132, 232),
    Color32::from_rgb(150, 168, 196),
];

/// Color of a person.
pub fn color(index: u8) -> Color32 {
    COLORS[usize::from(index) % COLORS.len()]
}

/// Something waits or needs a look. It is not an error.
pub(crate) const AMBER: Color32 = Color32::from_rgb(255, 205, 96);

/// Input that was not sent yet, and how the room is shown.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) command: Option<Command>,
    form: dialog::Form,
    /// The card with the people shows only its title.
    folded: bool,
    /// Moment at which the connection broke, in seconds.
    lost: Option<f64>,
}

impl State {
    /// Another project is open. Nothing that was chosen for the last one applies to it.
    pub(crate) fn reset(&mut self) {
        self.form = dialog::Form::default();
    }
    /// Turn to a part of the dialog by its place in the row.
    #[cfg(test)]
    pub(crate) fn show(&mut self, view: &View, index: usize) {
        self.form.turn(view, index);
    }
    /// The person closed the dialog, so its feedback was read.
    pub(crate) fn closed(&mut self, ctx: &egui::Context, view: &View) {
        self.form.close(ctx);
        if view.notice.is_some() && self.command.is_none() {
            self.command = Some(Command::Dismiss);
        }
    }
}

/// One line of text that ends with an ellipsis where its space ends.
fn fit(ui: &Ui, at: Pos2, width: f32, text: RichText) {
    let mode = Some(egui::TextWrapMode::Truncate);
    let text = egui::WidgetText::from(text);
    let galley = text.into_galley(ui, mode, width.max(1.), TextStyle::Body);
    let at = at - vec2(0., galley.size().y * 0.5);
    ui.painter().galley(at, galley, theme().text);
}

/// Sign of the connection. Its shape tells the same as its color.
fn dot(p: &Painter, center: Pos2, status: Status) {
    match status {
        Status::Live => {
            p.circle_filled(center, 4., CYAN);
        }
        Status::Connecting => {
            p.circle_stroke(center, 3.5, (1.5, theme().mid));
        }
        Status::Alone | Status::Away => {
            p.circle_stroke(center, 3.5, (1.5, AMBER));
            p.line_segment(
                [center + vec2(-5., 5.), center + vec2(5., -5.)],
                (1.5, AMBER),
            );
        }
    }
}

/// Edits that did not arrive yet.
fn waiting(count: usize) -> String {
    match count {
        1 => tr("1 edit waits", "1 düzenleme bekliyor").into(),
        n => tr("{} edits wait", "{} düzenleme bekliyor").replacen("{}", &n.to_string(), 1),
    }
}

/// What a role allows.
fn right(role: Role) -> &'static str {
    match role {
        Role::Owner => tr("Owner", "Oda sahibi"),
        Role::Editor => tr("Can edit", "Düzenleyebilir"),
        Role::Viewer => tr("Can only look around", "Yalnızca izleyebilir"),
    }
}

impl crate::Panels {
    /// Consume the wish of the person once after layout.
    pub fn take_room_command(&mut self) -> Option<Command> {
        self.room.command.take()
    }
}

const TAG: FontId = FontId::proportional(12.5);

/// Space that [`tag`] needs for a text.
pub fn tag_size(p: &Painter, text: &str) -> Vec2 {
    let size = p.layout_no_wrap(text.to_owned(), TAG, INSET).size();
    size + vec2(14., 5.)
}

/// Label of a person in the scene. The text is dark on every color of [`color`].
pub fn tag(p: &Painter, area: Rect, text: &str, color: Color32) {
    p.rect_filled(area.expand(1.), 5, Color32::from_black_alpha(120));
    p.rect_filled(area, 5, color);
    let text = p.layout_no_wrap(text.to_owned(), TAG, INSET);
    p.galley(area.center() - text.size() * 0.5, text, INSET);
}

/// What someone does, below their name or beside it. Empty for someone who looks around.
pub fn doing(activity: Activity, subject: Option<&str>, turkish: bool) -> String {
    let pick = |english: &str, turkish_text: &str| {
        String::from(if turkish { turkish_text } else { english })
    };
    match (activity, subject) {
        (Activity::Looking, _) => String::new(),
        (Activity::Moving, _) => pick("moving", "taşıyor"),
        (Activity::Editing, _) => pick("editing", "düzenliyor"),
        (Activity::Importing, _) => pick("adding a file", "dosya ekliyor"),
        (Activity::Playing, _) => pick("testing the game", "oyunu deniyor"),
        (Activity::Ai(AiStage::Working), Some(name)) if turkish => {
            format!("YZ ile {name} hazırlıyor")
        }
        (Activity::Ai(AiStage::Working), Some(name)) => format!("preparing {name} with AI"),
        (Activity::Ai(AiStage::Working), None) => pick("working with AI", "YZ ile çalışıyor"),
        (Activity::Ai(AiStage::Review), Some(name)) if turkish => {
            format!("YZ önerisini inceliyor: {name}")
        }
        (Activity::Ai(AiStage::Review), Some(name)) => format!("reviewing an AI proposal: {name}"),
        (Activity::Ai(AiStage::Review), None) => {
            pick("reviewing an AI proposal", "YZ önerisini inceliyor")
        }
    }
}

/// Name and activity for a label in the scene.
pub fn label(name: &str, activity: Activity, subject: Option<&str>, turkish: bool) -> String {
    let doing = doing(activity, subject, turkish);
    if doing.is_empty() {
        name.into()
    } else {
        format!("{name} · {doing}")
    }
}

/// Label of an AI proposal that waits for the approval of its owner.
pub fn proposal(name: &str, count: usize, turkish: bool) -> String {
    match (count, turkish) {
        (1, false) => format!("{name} · AI proposal"),
        (n, false) => format!("{name} · AI proposal · {n} changes"),
        (1, true) => format!("{name} · YZ önerisi"),
        (n, true) => format!("{name} · YZ önerisi · {n} değişiklik"),
    }
}
