//! Shared editing: every wish of a person becomes exactly one command, secrets stay off the
//! screen and nothing hides behind the edge of a small window.

use rengine_collab::{
    link::{Address, Invite},
    message::Key,
};
use rengine_core::{SceneCommand, SceneOp};
use uuid::Uuid;

use super::*;
use crate::{
    Notice,
    hub::Screen,
    panels::Dialog,
    room::{
        Activity, AiStage, Card, Command, Known, Link, Member, Reach, Recent, Role, Status, View,
        What, Why, color,
    },
};

const ME: Uuid = Uuid::from_u128(1);
const DENIZ: Uuid = Uuid::from_u128(2);
const EMRE: Uuid = Uuid::from_u128(3);
const ROOM: Uuid = Uuid::from_u128(9);

fn member(id: Uuid, name: &str, role: Role) -> Member {
    Member {
        id,
        name: name.into(),
        color: color(id.as_bytes()[15]),
        role,
        online: true,
        me: id == ME,
        activity: Activity::Looking,
        subject: None,
        elsewhere: None,
        proposal: 0,
    }
}

/// Room of this person with a friend who works in it and one who is away.
pub(super) fn view(role: Role) -> View {
    let mut deniz = member(DENIZ, "Deniz", Role::Editor);
    deniz.activity = Activity::Ai(AiStage::Working);
    deniz.subject = Some("Kulübe".into());
    deniz.proposal = 3;
    let mut emre = member(EMRE, "Emre", Role::Viewer);
    emre.online = false;
    if role != Role::Owner {
        deniz.role = Role::Owner;
    }
    View {
        status: Status::Live,
        name: "Pine Ridge".into(),
        hosting: role == Role::Owner,
        role: Some(role),
        people: vec![member(ME, "Samet", role), deniz, emre],
        own_name: "Samet".into(),
        reach: Reach {
            network: true,
            host: String::new(),
            port: 47_800,
        },
        address: Some("192.168.1.20".into()),
        latency: Some(24),
        share_previews: true,
        ..View::default()
    }
}

pub(super) fn inside(role: Role) -> Harness {
    let mut app = Harness::default();
    app.home.room = view(role);
    app
}

fn invitation() -> String {
    Invite {
        address: Address {
            room: ROOM,
            identity: [3; 32],
            hosts: vec!["192.168.1.20".into()],
            port: 47_800,
        },
        key: Key {
            id: [1; 16],
            secret: [2; 32],
        },
    }
    .text()
}

fn known(open: bool, hosting: bool) -> Known {
    Known {
        id: ROOM,
        name: "Pine Ridge".into(),
        hosting,
        role: if hosting { Role::Owner } else { Role::Editor },
        open,
        waiting: 0,
    }
}

impl Harness {
    fn dialog(&mut self) {
        self.panels.dialog = Some(Dialog::Room);
    }
    fn wish(&mut self) -> Option<Command> {
        self.panels.take_room_command()
    }
    /// Press a button and take the wish behind it.
    fn choose(&mut self, name: &str) -> Option<Command> {
        self.press_label(name);
        self.wish()
    }
    fn sees(&mut self, text: &str) -> bool {
        self.frame(vec![]);
        self.frame(vec![]);
        self.labels.iter().any(|(label, _)| label.contains(text))
    }
    fn key(&mut self, key: egui::Key) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }
    /// The banner waits a moment, because most connections come back at once.
    fn wait(&mut self) {
        for _ in 0..45 {
            self.frame(vec![]);
        }
    }
}

#[test]
fn a_project_opens_for_others_under_a_name() {
    let mut app = Harness::default();
    app.press_label("Room");
    assert!(app.sees("Work together"));
    // Nobody can open a room without a name.
    assert!(app.choose("Open the room").is_none());
    assert!(app.sees("Enter the name that the others should see."));
    app.press_label("For example Deniz");
    app.frame(vec![Event::Text("Samet".into())]);
    let reach = Reach {
        network: true,
        host: String::new(),
        port: 47_800,
    };
    let wish = app.choose("Open the room");
    assert!(wish == Some(Command::Open("Samet".into(), reach.clone())));
    // The honest part about the internet is one click away.
    app.press_label("Friends in another network, port");
    app.wait();
    assert!(app.sees("REngine has no server in between."));
    assert!(app.sees("your router passes TCP port 47800 on to this computer"));
    app.press_label("Only this computer");
    let wish = app.choose("Open the room");
    let local = Reach {
        network: false,
        ..reach
    };
    assert!(wish == Some(Command::Open("Samet".into(), local)));
}

#[test]
fn a_request_or_a_test_keeps_the_open_project_in_place() {
    for playing in [true, false] {
        let mut app = Harness::default();
        app.home.room.own_name = "Samet".into();
        app.home.room.rooms = vec![known(false, true)];
        app.playing = playing;
        app.assistant.busy = !playing;
        app.dialog();
        assert!(app.choose("Open the room").is_none());
        assert!(app.sees("Stop Play or finish the current request first."));
        app.press_label("Your rooms");
        assert!(app.choose("Open again").is_none());
    }
}

#[test]
fn an_invitation_is_checked_at_once_and_stays_hidden() {
    let link = invitation();
    let mut app = Harness::default();
    app.home.room.own_name = "Samet".into();
    app.dialog();
    app.press_label("Join a room");
    assert!(app.sees("Paste an invitation link first."));
    // The field has the keyboard already.
    app.frame(vec![Event::Paste("https://example.org".into())]);
    assert!(app.sees("This is not a room invitation. Copy the whole link again."));
    app.key(egui::Key::Enter);
    assert!(app.wish().is_none());
    assert!(app.choose("Join").is_none());

    let select = Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    let hidden = "•".repeat("https://example.org".len());
    app.press_label(&hidden);
    app.frame(vec![select]);
    app.frame(vec![Event::Paste(link.clone())]);
    assert!(app.sees("Room at 192.168.1.20  ·  port 47800"));
    assert!(!app.sees("rengine://"), "the link is as private as a key");
    let wish = app.choose("Join");
    let name = "Samet".to_owned();
    assert!(wish == Some(Command::Join { link, name }));

    // The invitation did its work, so the editor forgets it.
    app.home.room.status = Status::Connecting;
    app.frame(vec![]);
    app.home.room.status = Status::Alone;
    assert!(app.sees("Paste the link you received"));
}

#[test]
fn enter_joins_with_a_complete_invitation() {
    let mut app = Harness::turkish();
    app.home.room.own_name = "Samet".into();
    app.home.screen = Screen::Center;
    app.press_label("Odaya katıl");
    app.frame(vec![]);
    app.frame(vec![Event::Paste(invitation())]);
    assert!(app.wish().is_none());
    app.key(egui::Key::Enter);
    assert!(matches!(app.wish(), Some(Command::Join { .. })));
}

#[test]
fn a_connection_in_progress_can_be_cancelled_and_hurried() {
    let mut app = Harness::default();
    app.home.room = View {
        status: Status::Connecting,
        name: "Pine Ridge".into(),
        ..View::default()
    };
    app.dialog();
    assert!(app.sees("Connecting to the room…"));
    assert!(!app.sees("Try now"));
    assert!(app.choose("Cancel") == Some(Command::Leave));
    app.home.room.trouble = Some("The room is busy. Try again in a moment.".into());
    assert!(app.sees("The room is busy. Try again in a moment."));
    assert!(app.choose("Try now") == Some(Command::Retry));
}

#[test]
fn known_rooms_can_be_entered_again_or_forgotten_after_a_question() {
    let mut app = Harness::default();
    app.home.room.rooms = vec![known(true, false)];
    app.home.room.rooms[0].waiting = 2;
    app.dialog();
    // The open project belongs to a room, so the list comes first.
    assert!(app.sees("Can edit  ·  this project  ·  2 edits wait"));
    assert!(app.choose("Return") == Some(Command::Return(ROOM)));
    assert!(app.choose("Forget").is_none());
    assert!(app.sees("Forget the room Pine Ridge?"));
    assert!(app.sees("Edits that did not arrive yet stay in your copy only."));
    assert!(app.choose("Cancel").is_none());
    assert!(app.choose("Forget").is_none());
    assert!(app.choose("Forget") == Some(Command::Forget(ROOM)));

    app.home.room.rooms.clear();
    app.press_label("Your rooms");
    assert!(app.sees("There is no room yet."));
}

#[test]
fn only_the_owner_changes_permissions_and_removes_people() {
    let mut app = inside(Role::Owner);
    app.dialog();
    app.press_label("People");
    assert!(app.sees("Samet (you)"));
    assert!(app.sees("Not here"));
    assert!(app.choose("Remove").is_none());
    assert!(app.sees("Remove Emre from the room?"));
    assert!(app.choose("Remove") == Some(Command::Remove(EMRE)));
    // Emre is the last person in the list and only looks around.
    app.press_label("Can only look around");
    app.frame(vec![]);
    let wish = app.choose("Can edit");
    assert!(wish == Some(Command::Role(EMRE, Role::Editor)));
    let previews = "People who only look around see proposals too";
    assert!(app.choose(previews) == Some(Command::OpenPreviews(true)));

    for role in [Role::Editor, Role::Viewer] {
        let mut app = inside(role);
        app.dialog();
        assert!(app.sees("Samet (you)"));
        assert!(!app.sees("Remove"));
        assert!(!app.sees("Invite"));
        assert!(!app.sees(previews));
        let own = app.choose("Show my proposals in the scene before I approve them");
        let expected = (role == Role::Editor).then_some(Command::SharePreviews(false));
        assert!(own == expected);
    }
}

#[test]
fn a_new_invitation_goes_to_the_clipboard_but_never_to_the_screen() {
    let mut app = inside(Role::Owner);
    // Without anyone else the invitation comes first.
    app.home.room.people.truncate(1);
    app.home.room.links.push(Link {
        id: [7; 16],
        text: "rengine://join/old".into(),
        role: Role::Viewer,
        minutes: 90,
        uses: 3,
    });
    app.dialog();
    assert!(app.sees("Can only look around  ·  1 h left  ·  for 3 people"));
    let wish = app.choose("Create and copy link");
    let expected = Command::Invite {
        role: Role::Editor,
        hours: 24,
        uses: 1,
    };
    assert!(wish == Some(expected));
    app.frame(vec![]);
    assert!(app.copied.is_empty());
    let text = invitation();
    app.home.room.links.push(Link {
        id: [8; 16],
        text: text.clone(),
        role: Role::Editor,
        minutes: 24 * 60,
        uses: 1,
    });
    assert!(app.sees("The link is in the clipboard."));
    assert_eq!(app.copied, [text]);
    assert!(app.sees("Copied"));
    assert!(!app.sees("rengine://"));
    app.press_label("Copy link");
    assert_eq!(app.copied.len(), 2);
    assert_eq!(app.copied[1], "rengine://join/old");
    // The oldest link is the last one in the list.
    assert!(app.choose("Withdraw") == Some(Command::Revoke([7; 16])));
    assert!(app.sees("In your network the link leads to 192.168.1.20:47800."));

    app.home.room.reach.network = false;
    assert!(app.sees("Only this computer can enter this room."));
    app.home.room.reach = Reach {
        network: true,
        host: "ev.example.org".into(),
        port: 5000,
    };
    assert!(app.sees("From another network it leads to ev.example.org:5000."));
    app.home.room.reach.host.clear();
    app.home.room.address = None;
    assert!(app.sees("This computer is in no network right now"));
}

#[test]
fn a_room_with_guests_closes_only_after_a_question() {
    let mut app = inside(Role::Owner);
    app.dialog();
    assert!(app.choose("Close the room").is_none());
    assert!(app.sees("1 person loses the connection."));
    assert!(app.choose("Cancel").is_none());
    assert!(app.choose("Close the room").is_none());
    assert!(app.choose("Close the room") == Some(Command::Leave));

    app.home.room.people.truncate(1);
    assert!(app.choose("Close the room") == Some(Command::Leave));
    let mut app = inside(Role::Editor);
    app.dialog();
    assert!(app.choose("Leave the room") == Some(Command::Leave));
}

#[test]
fn escape_answers_the_question_about_the_room_with_no() {
    let mut app = inside(Role::Owner);
    app.home.screen = crate::hub::Screen::Confirm;
    app.frame(vec![]);
    assert!(app.sees("1 person loses the connection."));
    app.key(egui::Key::Escape);
    let command = app.panels.take_project_command();
    assert!(matches!(command, Some(crate::hub::Command::Cancel)));
    assert!(app.panels.take_project_command().is_none(), "asked once");
}

#[test]
fn feedback_of_the_dialog_is_dismissed_with_it() {
    let mut app = Harness::turkish();
    app.home.room.notice = Some(Notice::error("Open a project first."));
    app.dialog();
    assert!(app.sees("Önce bir proje açın."));
    app.key(egui::Key::Escape);
    assert!(app.panels.dialog.is_none());
    assert!(app.wish() == Some(Command::Dismiss));
}

#[test]
fn the_latest_changes_read_as_sentences() {
    let mut app = inside(Role::Editor);
    let entry = |who, what, name: &str, count, age| Recent {
        who,
        what,
        name: name.into(),
        count,
        age,
    };
    app.dialog();
    app.press_label("Latest changes");
    assert!(app.sees("Nothing has changed since you entered."));
    app.home.room.recent = vec![
        entry(DENIZ, What::Moved, "Kulübe", 4, 5),
        entry(ME, What::Settings, "", 1, 130),
        entry(Uuid::from_u128(77), What::Deleted, "Çam", 1, 7300),
    ];
    for (sentence, age) in [
        ("Deniz moved Kulübe and 3 more", "just now"),
        ("Samet changed the project settings", "2 min ago"),
        ("Someone deleted Çam", "2 h ago"),
    ] {
        assert!(app.sees(sentence) && app.sees(age), "{sentence}");
    }
    app.assistant.settings.user.turkish = true;
    assert!(app.sees("Deniz taşıdı: Kulübe ve 3 öğe daha"));
}

/// Left edge, width and inner margin of the card with the people.
const CARD: [f32; 3] = [184. + 12., 236., 10.];

#[test]
fn people_can_be_visited_followed_and_their_proposal_shown() {
    let mut app = inside(Role::Editor);
    assert!(app.sees("In the room  ·  2"));
    assert!(app.sees("preparing Kulübe with AI"));
    assert!(!app.sees("Emre"), "the card only has people who are here");
    let name = app.target("Deniz");
    app.click(name);
    assert!(app.wish() == Some(Command::Visit(DENIZ)));

    let about = app.target("preparing Kulübe with AI");
    let middle = (name.y + about.y) * 0.5;
    let right = CARD[0] + CARD[1] - CARD[2] - 4.;
    let follow = pos2(right - 12., middle);
    let peek = pos2(right - 12. - 27., middle);
    app.click(follow);
    assert!(app.wish() == Some(Command::Follow(Some(DENIZ))));
    app.click(peek);
    assert!(app.wish() == Some(Command::Peek(Some(DENIZ))));
    app.home.room.following = Some(DENIZ);
    app.home.room.peek = Some(DENIZ);
    assert!(app.sees("You follow this view"));
    app.click(follow);
    assert!(app.wish() == Some(Command::Follow(None)));
    app.click(peek);
    assert!(app.wish() == Some(Command::Peek(None)));

    // Without a proposal there is nothing to show, and the space belongs to the name.
    app.home.room.people[1].proposal = 0;
    app.home.room.following = None;
    app.frame(vec![]);
    app.click(peek);
    assert!(app.wish() == Some(Command::Visit(DENIZ)));

    app.press_label("In the room  ·  2");
    assert!(!app.sees("preparing Kulübe with AI"));
    app.press_label("In the room  ·  2");
    assert!(app.sees("preparing Kulübe with AI"));
}

#[test]
fn an_owner_without_company_gets_a_way_to_invite() {
    let mut app = inside(Role::Owner);
    app.home.room.people.truncate(1);
    app.press_label("Invite someone…");
    assert!(matches!(app.panels.dialog, Some(Dialog::Room)));
    assert!(app.sees("Create and copy link"));
}

#[test]
fn cards_keep_the_pointer_away_from_the_scene() {
    let mut app = inside(Role::Editor);
    app.home.room.card = Some(Card {
        item: "Kulübe".into(),
        why: Why::Gone,
        by: Some(DENIZ),
        more: 0,
        behind: 0,
        replaceable: true,
    });
    let title = app.target("In the room  ·  2");
    let sentence = app.target("Deniz deleted Kulübe");
    let press = |app: &mut Harness, pos| {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        app.frame(vec![Event::PointerMoved(pos)]);
        let down = app.frame(vec![button(true)]).viewport;
        let held = down.is_pointer_button_down_on();
        app.frame(vec![button(false)]).viewport.clicked() || held
    };
    // Between the title and the first person, and beside the sentence.
    let gap = pos2(title.x, title.y + 12.5);
    assert!(!press(&mut app, gap));
    assert!(!press(&mut app, sentence));
    assert!(press(&mut app, pos2(500., 420.)));
}

#[test]
fn a_lost_connection_explains_itself_and_offers_a_new_attempt() {
    let mut app = inside(Role::Editor);
    app.home.room.status = Status::Away;
    app.home.room.waiting = 2;
    app.home.room.trouble = Some("The connection was closed.".into());
    let banner = "No connection to the room";
    assert!(!app.sees(banner), "a short break is not worth a warning");
    app.wait();
    assert!(app.sees(banner));
    assert!(app.sees("The connection was closed."));
    assert!(app.sees("2 edits wait"));
    assert!(app.choose("Try now") == Some(Command::Retry));
    // People who only look around have nothing that waits.
    app.home.room.role = Some(Role::Viewer);
    app.home.room.waiting = 0;
    assert!(app.sees("You see the last state."));
    app.home.room.status = Status::Live;
    assert!(!app.sees(banner));
}

#[test]
fn a_refused_edit_can_replace_the_newer_one_or_go() {
    let mut app = inside(Role::Editor);
    let card = Card {
        item: "Kulübe".into(),
        why: Why::Fields(vec![
            "color".into(),
            "transform.translation".into(),
            "transform.rotation".into(),
        ]),
        by: Some(DENIZ),
        more: 1,
        behind: 2,
        replaceable: true,
    };
    app.home.room.card = Some(card.clone());
    assert!(app.sees("Deniz changed Kulübe at the same time"));
    assert!(app.sees("Your edit was not applied. It touches: color, position, rotation"));
    assert!(app.sees("1 more item of the same edit"));
    assert!(app.sees("2 more edits wait for your decision"));
    assert!(app.choose("Use mine") == Some(Command::Settle(true)));
    assert!(app.choose("Keep theirs") == Some(Command::Settle(false)));

    app.home.room.card = Some(Card {
        item: String::new(),
        why: Why::Locked,
        by: None,
        more: 0,
        behind: 0,
        replaceable: false,
    });
    assert!(app.sees("This is locked"));
    assert!(!app.sees("Use mine"));
    assert!(app.choose("Got it") == Some(Command::Settle(false)));
}

#[test]
fn every_reason_reads_well_with_and_without_names() {
    let mut app = inside(Role::Editor);
    let reasons = [
        Why::Fields(vec!["name".into()]),
        Why::Gone,
        Why::Exists,
        Why::InUse,
        Why::Locked,
    ];
    for turkish in [false, true] {
        app.assistant.settings.user.turkish = turkish;
        for why in &reasons {
            for (item, by) in [("Kulübe", Some(DENIZ)), ("", None)] {
                app.home.room.card = Some(Card {
                    item: item.into(),
                    why: why.clone(),
                    by,
                    more: 0,
                    behind: 0,
                    replaceable: true,
                });
                app.frame(vec![]);
                app.frame(vec![]);
                let words = |c: &str| app.labels.iter().any(|(label, _)| label.contains(c));
                assert!(!words("{who}") && !words("{item}"), "{why:?}");
                assert!(words(item), "{why:?}");
            }
        }
    }
}

#[test]
fn the_header_shows_the_connection_and_how_many_people_are_here() {
    for (turkish, live, connecting, away) in [
        (false, "Room  ·  2", "Connecting…", "Offline"),
        (true, "Oda  ·  2", "Bağlanıyor…", "Bağlantı yok"),
    ] {
        let mut app = inside(Role::Editor);
        app.assistant.settings.user.turkish = turkish;
        for (status, text) in [
            (Status::Live, live),
            (Status::Connecting, connecting),
            (Status::Away, away),
        ] {
            app.home.room.status = status;
            let pos = app.target(text);
            assert!(pos.y < 54., "{text} belongs to the header");
        }
        // The dialog opens from every state.
        app.press_label(away);
        assert!(matches!(app.panels.dialog, Some(Dialog::Room)));
    }
}

#[test]
fn the_people_stay_below_the_tools_of_a_narrow_scene() {
    let mut app = inside(Role::Editor);
    for width in [900., 1372.] {
        app.size = Some(vec2(width, 540.));
        app.frame(vec![]);
        app.frame(vec![]);
        let tools = app.target("Rotate");
        let people = app.target("In the room  ·  2");
        assert!(people.y > tools.y + 25., "{width} {people:?} {tools:?}");
    }
}

#[test]
fn someone_who_looks_around_can_choose_a_scene_but_change_nothing()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = inside(Role::Viewer);
    let command = SceneCommand::New("Ada".into());
    app.scene.edit(&[SceneOp::Scene { command }])?;
    let start = app.scene.startup_scene().to_owned();
    assert!(app.sees("View only"));
    assert!(!app.sees("Rotate"), "tools would do nothing");
    app.press_label("Ada");
    app.frame(vec![]);
    assert!(!app.sees("Make this the first scene"));
    assert!(!app.sees("New scene name"));
    let entry = app.target(&format!("★ {start}"));
    app.frame(vec![Event::PointerMoved(entry)]);
    let button = |pressed| Event::PointerButton {
        pos: entry,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let mut actions = app.frame(vec![button(true)]).actions;
    actions.extend(app.frame(vec![button(false)]).actions);
    assert_eq!(actions, [Action::Scene(SceneCommand::Open(start))]);
    Ok(())
}

#[test]
fn the_project_center_leads_into_a_room() {
    let mut app = Harness::default();
    app.home.screen = Screen::Welcome;
    app.press_label("Join a room");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(crate::hub::Command::Continue)
    ));
    app.home.screen = Screen::Center;
    assert!(app.sees("Invitation link"));
    assert!(!app.sees("Share project"), "no project is open here");
    app.key(egui::Key::Escape);
    app.home.room.status = Status::Connecting;
    app.press_label("Connecting…");
    assert!(app.choose("Cancel") == Some(Command::Leave));
}

#[test]
fn leaving_with_guests_names_them_and_hides_no_unsaved_work() {
    let mut app = inside(Role::Owner);
    app.home.screen = Screen::Confirm;
    app.dialog();
    assert!(app.sees("Close the room?"));
    assert!(app.sees("1 person loses the connection."));
    assert!(!app.sees("Leave without saving"));
    assert!(!app.sees("Latest changes"), "one question at a time");
    app.press_label("Close the room");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(crate::hub::Command::Leave(false))
    ));
    app.press_label("Cancel");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(crate::hub::Command::Cancel)
    ));
    // Others can go on while the question is open.
    app.home.dirty = true;
    assert!(app.sees("Save your changes?"));
    assert!(app.sees("The room closes too. 1 person loses the connection."));
    app.press_label("Save");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(crate::hub::Command::Leave(true))
    ));
    // The dialog waited behind the question.
    app.home.screen = Screen::Editor;
    app.home.dirty = false;
    assert!(app.sees("Latest changes"));
}

/// Fill the room with long names and everything that can appear at once.
pub(super) fn crowded(role: Role) -> View {
    let mut view = view(role);
    view.name = "Karlı Tepeler ve Kayıp Kulübenin Uzun Hikâyesi".into();
    for i in 0..13 {
        let mut one = member(
            Uuid::from_u128(20 + i),
            "Abdurrahman Büyükkaraca",
            Role::Editor,
        );
        one.activity = Activity::Ai(AiStage::Review);
        one.subject = Some("Çok uzun adlı ahşap kulübe".into());
        one.elsewhere = Some("Karlı tepelerin ardı".into());
        one.proposal = 9;
        view.people.push(one);
    }
    view.links = (0..6)
        .map(|i| Link {
            id: [i; 16],
            text: invitation(),
            role: Role::Viewer,
            minutes: 9000,
            uses: 12,
        })
        .collect();
    view.recent = (0..60)
        .map(|i| Recent {
            who: DENIZ,
            what: What::Changed,
            name: "Çok uzun adlı ahşap kulübe".into(),
            count: 12,
            age: i * 700,
        })
        .collect();
    view.rooms = (0..9)
        .map(|i| Known {
            id: Uuid::from_u128(40 + i),
            waiting: 3,
            ..known(i == 0, i % 2 == 0)
        })
        .collect();
    view.downloads = Some((40, 3));
    view.uploads = Some((70, 1));
    view.waiting = 12;
    view.notice = Some(Notice::error(
        "The port of this room was in use, so it has a new one. Old links and returning friends need a new invitation.",
    ));
    view.trouble =
        Some("The room uses another version of REngine. Everyone needs the same version.".into());
    view.card = Some(Card {
        item: "Çok uzun adlı ahşap kulübe".into(),
        why: Why::Fields(vec![
            "transform.translation".into(),
            "illuminance_lux".into(),
            "azimuth_degrees".into(),
            "color".into(),
            "name".into(),
        ]),
        by: Some(Uuid::from_u128(20)),
        more: 5,
        behind: 4,
        replaceable: true,
    });
    view
}

const SIZES: [egui::Vec2; 4] = [
    vec2(900., 540.),
    vec2(1024., 680.),
    vec2(1360., 800.),
    vec2(1920., 1080.),
];

#[test]
fn every_part_of_the_dialog_fits_in_every_window() {
    let sizes = SIZES
        .into_iter()
        .chain([vec2(600., 360.), vec2(460., 640.)]);
    for size in sizes {
        for turkish in [false, true] {
            // One window lives through all of it, as on a real computer.
            let mut app = Harness {
                size: Some(size),
                ..Harness::default()
            };
            app.assistant.settings.user.turkish = turkish;
            for (status, role, pages) in [
                (Status::Alone, None, 0..3),
                (Status::Connecting, None, 0..1),
                (Status::Live, Some(Role::Owner), 0..3),
                (Status::Away, Some(Role::Owner), 0..3),
                (Status::Live, Some(Role::Viewer), 0..2),
            ] {
                for page in pages {
                    app.assistant.settings.user.high_contrast = page == 1;
                    app.home.room = crowded(role.unwrap_or(Role::Owner));
                    app.home.room.status = status;
                    app.home.room.role = role;
                    app.home.room.reach.host = "ev.example.org".into();
                    app.dialog();
                    app.panels.room.show(&app.home.room, page);
                    for _ in 0..4 {
                        app.frame(vec![]);
                    }
                    let id = egui::Id::new("project_dialog");
                    let area = app.ctx.memory(|m| m.area_rect(id));
                    let screen = Rect::from_min_size(Pos2::ZERO, size).expand(0.5);
                    assert!(
                        area.is_some_and(|area| screen.contains_rect(area)),
                        "{size:?} {status:?} {role:?} page {page} turkish {turkish}: {area:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn cards_stay_inside_the_scene_and_apart_from_each_other() {
    for size in SIZES {
        for turkish in [false, true] {
            let mut app = Harness {
                size: Some(size),
                ..Harness::default()
            };
            app.assistant.settings.user.turkish = turkish;
            app.home.room = crowded(Role::Editor);
            for (status, decision) in [
                (Status::Away, true),
                (Status::Live, true),
                (Status::Live, false),
            ] {
                app.home.room.status = status;
                if !decision {
                    app.home.room.card = None;
                }
                app.wait();
                let scene = app.frame(vec![]).viewport.rect;
                let cards = app.cards.clone();
                // The decision is always there. The rest needs its space.
                let least = if size.y > 600. && decision { 2 } else { 1 };
                assert!(cards.len() >= least, "{size:?} {cards:?}");
                for (i, (card, visible)) in cards.iter().enumerate() {
                    assert!(scene.contains_rect(*card), "{size:?} {card:?} {scene:?}");
                    assert!(visible.contains_rect(*card), "{size:?} {card:?} is cut");
                    for (other, _) in &cards[i + 1..] {
                        assert!(!card.intersects(*other), "{size:?} {card:?} {other:?}");
                    }
                }
            }
        }
    }
}
