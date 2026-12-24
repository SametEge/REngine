//! The dialog of a room: open, join or return to one, people and their permissions,
//! invitations and the latest changes.

use std::collections::BTreeSet;

use egui::{
    Align, Button, CollapsingHeader, ComboBox, Context, DragValue, Id, Layout, Margin, ScrollArea,
    TextEdit, WidgetInfo, WidgetType, pos2, text_edit::TextEditState,
};
use rengine_collab::{
    link::{Invite, valid_host},
    message::{MAX_ONLINE, label as readable},
};
use zeroize::{Zeroize, Zeroizing};

use super::{
    overlay::{lost, portrait, put, status_text, transfers},
    *,
};
use crate::{
    PanelModel, Panels,
    assistant::{heading, primary},
    controls::{Icon, RED, button, click, line, row},
    hub::Screen,
    locale::feedback,
};

/// Characters in a display name.
const NAME: usize = 24;
/// Port of a new room, as in the server.
const PORT: u16 = 47_800;
/// The runtime answers with the same sentence.
const BUSY: &str = "Stop Play or finish the current request first.";
/// Text fields are as tall as the buttons.
const PAD: Margin = Margin::symmetric(9, 5);
/// Lifetime of a new invitation in hours.
const HOURS: [u32; 4] = [1, 24, 24 * 7, 24 * 30];

/// Part of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    /// Open a room for the current project.
    Share,
    /// Use an invitation.
    Join,
    /// Rooms to go back to.
    Rooms,
    /// Who belongs to the room.
    People,
    /// Links of the owner.
    Invite,
    /// Latest changes.
    Recent,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Share => tr("Share project", "Projeyi paylaş"),
            Self::Join => tr("Join a room", "Odaya katıl"),
            Self::Rooms => tr("Your rooms", "Odalarınız"),
            Self::People => tr("People", "Kişiler"),
            Self::Invite => tr("Invite", "Davet et"),
            Self::Recent => tr("Latest changes", "Son değişiklikler"),
        }
    }
}

/// A step that needs a second look.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Remove(Uuid),
    Forget(Uuid),
    Close,
}

/// What a person typed or chose and did not send yet.
pub(super) struct Form {
    /// Open part. None until the dialog is drawn, so it starts where it helps most.
    page: Option<Page>,
    name: Option<String>,
    /// As private as a password.
    link: Zeroizing<String>,
    /// The link field takes the keyboard once.
    focus: bool,
    reach: Option<Reach>,
    role: Role,
    hours: u32,
    uses: u8,
    /// Invitations from before the last wish for a new one. The next new one gets copied.
    asked: Option<BTreeSet<[u8; 16]>>,
    /// Invitation in the clipboard.
    copied: Option<[u8; 16]>,
    ask: Option<Ask>,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            page: None,
            name: None,
            link: Zeroizing::default(),
            focus: false,
            reach: None,
            role: Role::Editor,
            hours: 24,
            uses: 1,
            asked: None,
            copied: None,
            ask: None,
        }
    }
}

impl Form {
    /// Show this part next.
    pub(super) fn open(&mut self, page: Page) {
        self.page = Some(page);
    }

    #[cfg(test)]
    pub(super) fn turn(&mut self, view: &View, index: usize) {
        self.page = pages(view, true).0.get(index).copied();
    }

    /// The typed name. None while it is not usable.
    fn name(&self) -> Option<String> {
        readable(self.name.as_deref()?, NAME)
    }

    /// Forget the pasted link, also in the undo history of its field.
    fn clear_link(&mut self, ctx: &Context) {
        if !self.link.is_empty() {
            self.link.zeroize();
            ctx.data_mut(|data| data.remove::<TextEditState>(field_id()));
        }
    }

    /// The dialog is closed. Open questions and secrets go with it.
    pub(super) fn close(&mut self, ctx: &Context) {
        self.clear_link(ctx);
        self.page = None;
        self.asked = None;
        self.copied = None;
        self.ask = None;
    }
}

fn field_id() -> Id {
    Id::new("room_link")
}

fn paragraph(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(14.).color(theme().mid));
}

/// Title of a field or of a group.
fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(3.);
    ui.label(RichText::new(text).strong());
}

/// Main action of a page. The reason stands beside it while it does not work.
fn action(ui: &mut Ui, title: &str, reason: Option<&str>) -> bool {
    ui.add_space(3.);
    ui.horizontal_wrapped(|ui| {
        let clicked = primary(ui, title, reason.is_none());
        if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
            paragraph(ui, &feedback(reason));
        }
        clicked
    })
    .inner
}

/// The name that the others see.
fn name_field(ui: &mut Ui, form: &mut Form, view: &View) {
    let name = form.name.get_or_insert_with(|| view.own_name.clone());
    caption(
        ui,
        tr("Your name for the others", "Diğerlerinin göreceği adınız"),
    );
    let width = ui.available_width().min(300.);
    let field = TextEdit::singleline(name)
        .id_salt("room_name")
        .char_limit(NAME)
        .margin(PAD)
        .hint_text(tr("For example Deniz", "Örneğin Deniz"))
        .desired_width(width);
    ui.add(field);
}

/// Why no other room can open now.
fn blocked(model: &PanelModel<'_>) -> Option<&'static str> {
    let view = model.assistant;
    (model.playing || view.busy || view.review.is_some()).then_some(BUSY)
}

/// Settings of the last own room. The first one is open for the own network, because a
/// room is there to work with others.
fn first_reach(view: &View) -> Reach {
    let mut reach = view.reach.clone();
    if reach.port == 0 {
        reach.port = PORT;
    }
    if !view.rooms.iter().any(|room| room.hosting) {
        reach.network = true;
    }
    reach
}

/// What a room needs beyond the own network. REngine cannot do any of it.
fn internet(ui: &mut Ui, port: u16) {
    for text in [
        tr(
            "REngine has no server in between. Friends in another network need one of these ways:",
            "REngine arada bir sunucu kullanmaz. Başka ağdaki arkadaşlarınız için şu yollardan biri gerekir:",
        ),
        tr(
            "•  Port forwarding: your router passes TCP port {} on to this computer, and the link has your public address.",
            "•  Port yönlendirme: modeminiz TCP {} portunu bu bilgisayara yönlendirir, bağlantıda genel adresiniz bulunur.",
        ),
        tr(
            "•  A private network (VPN) that both of you use, and the link has the address of this computer in it.",
            "•  İkinizin de kullandığı bir özel ağ (VPN), bağlantıda bu bilgisayarın oradaki adresi bulunur.",
        ),
        tr(
            "Some internet providers give you no public address of your own. Then only a private network works.",
            "Bazı internet sağlayıcıları size ait bir genel adres vermez. O zaman yalnızca özel ağ işe yarar.",
        ),
    ] {
        paragraph(ui, &text.replacen("{}", &port.to_string(), 1));
    }
}

fn share(ui: &mut Ui, form: &mut Form, view: &View) {
    paragraph(
        ui,
        tr(
            "Everyone in a room works on this project at the same time. You decide who can edit and who can only look around.",
            "Odadaki herkes bu projede aynı anda çalışır. Kimin düzenleyebileceğine, kimin yalnızca izleyebileceğine siz karar verirsiniz.",
        ),
    );
    name_field(ui, form, view);
    let reach = form.reach.get_or_insert_with(|| first_reach(view));
    caption(ui, tr("Who can reach the room?", "Odaya kim ulaşabilsin?"));
    ui.radio_value(
        &mut reach.network,
        true,
        tr("Computers in my network", "Ağımdaki bilgisayarlar"),
    );
    ui.horizontal_top(|ui| {
        ui.add_space(14.);
        ui.vertical(|ui| {
            paragraph(
                ui,
                tr(
                    "Windows may ask once whether others can reach REngine. Allow it for private networks.",
                    "Windows bir kez, diğerlerinin REngine’e ulaşmasına izin verip vermediğinizi sorabilir. Özel ağlar için izin verin.",
                ),
            );
        });
    });
    ui.radio_value(
        &mut reach.network,
        false,
        tr(
            "Only this computer, to try it with a second window",
            "Yalnızca bu bilgisayar, ikinci pencereyle denemek için",
        ),
    );
    CollapsingHeader::new(tr(
        "Friends in another network, port",
        "Başka ağdaki arkadaşlar, port",
    ))
    .id_salt("room_outside")
    .show(ui, |ui| {
        if reach.network {
            internet(ui, reach.port);
            caption(
                ui,
                tr(
                    "Address for these friends (optional)",
                    "Bu arkadaşlar için adres (isteğe bağlı)",
                ),
            );
            let field = TextEdit::singleline(&mut reach.host)
                .id_salt("room_host")
                .char_limit(253)
                .margin(PAD)
                .hint_text(tr("Public or VPN address", "Genel adres veya VPN adresi"));
            ui.add(field.desired_width(ui.available_width().min(300.)));
            if !usable(&reach.host) {
                ui.colored_label(RED, feedback(NO_HOST));
            }
        }
        ui.horizontal(|ui| {
            ui.label("Port");
            ui.add(DragValue::new(&mut reach.port).range(1024..=65_535));
        });
    });
}

/// The address for friends is optional.
fn usable(host: &str) -> bool {
    host.trim().is_empty() || valid_host(host.trim())
}

/// Open the room with these settings. This stays in view while they scroll.
fn start(ui: &mut Ui, form: &Form, busy: Option<&str>) -> Option<Command> {
    let name = form.name();
    let mut reach = form.reach.clone()?;
    reach.host = if reach.network {
        reach.host.trim().to_owned()
    } else {
        String::new()
    };
    let reason = busy
        .or(name.is_none().then_some(NO_NAME))
        .or((!usable(&reach.host)).then_some(NO_HOST));
    let open = action(ui, tr("Open the room", "Odayı aç"), reason);
    name.filter(|_| open).map(|name| Command::Open(name, reach))
}

const NO_NAME: &str = "Enter the name that the others should see.";
const NO_HOST: &str = "This is not a valid address. Use a name or an IP address without spaces.";

fn join(ui: &mut Ui, form: &mut Form, view: &View, busy: Option<&str>) -> Option<Command> {
    name_field(ui, form, view);
    let name = form.name();
    caption(ui, tr("Invitation link", "Davet bağlantısı"));
    let field = TextEdit::singleline(&mut *form.link)
        .id(field_id())
        .password(true)
        .margin(PAD)
        .hint_text(tr(
            "Paste the link you received",
            "Aldığınız bağlantıyı yapıştırın",
        ))
        .desired_width(ui.available_width());
    let field = ui.add(field);
    if std::mem::take(&mut form.focus) {
        field.request_focus();
    }
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut reason = busy.or(name.is_none().then_some(NO_NAME));
    if form.link.trim().is_empty() {
        paragraph(
            ui,
            tr(
                "The link is as private as a password, so it stays hidden here.",
                "Bağlantı bir parola kadar gizlidir, bu yüzden burada görünmez.",
            ),
        );
        reason = reason.or(Some("Paste an invitation link first."));
    } else {
        match Invite::parse(&form.link) {
            Ok(invite) => {
                let address = &invite.address;
                let hosts = address.hosts.join(", ");
                let text = tr("Room at {}", "Odanın adresi: {}");
                let place = format!("{hosts}  ·  port {}", address.port);
                ui.label(RichText::new(text.replacen("{}", &place, 1)).color(CYAN));
            }
            Err(error) => {
                let error = error.to_string();
                ui.colored_label(RED, feedback(&error));
                // The sentence stands right above the button already.
                reason = reason.or(Some(""));
            }
        }
    }
    let ready = reason.is_none();
    let join = action(ui, tr("Join", "Katıl"), reason) || enter && ready;
    ui.add_space(3.);
    paragraph(
        ui,
        tr(
            "The project is copied to this computer and stays here when you leave. Your chat, AI accounts, keys and credits never go to the room.",
            "Proje bu bilgisayara kopyalanır, odadan ayrılsanız da kalır. Sohbetiniz, YZ hesaplarınız, anahtarlarınız ve kredileriniz odaya hiç gönderilmez.",
        ),
    );
    name.filter(|_| join).map(|name| Command::Join {
        link: form.link.to_string(),
        name,
    })
}

fn title(name: &str) -> &str {
    if name.is_empty() {
        tr("Room without a name", "Adsız oda")
    } else {
        name
    }
}

fn rooms(ui: &mut Ui, form: &mut Form, view: &View, busy: Option<&str>) -> Option<Command> {
    if view.rooms.is_empty() {
        paragraph(
            ui,
            tr(
                "There is no room yet. Rooms that you open or join appear here, so you can return to them.",
                "Henüz oda yok. Açtığınız ve katıldığınız odalar burada görünür, istediğiniz zaman geri dönersiniz.",
            ),
        );
        return None;
    }
    if let Some(busy) = busy {
        paragraph(ui, &feedback(busy));
    }
    let mut command = None;
    for (i, room) in view.rooms.iter().enumerate() {
        if i > 0 {
            ui.separator();
        }
        ui.push_id(room.id, |ui| {
            ui.label(
                RichText::new(title(&room.name))
                    .size(16.)
                    .color(theme().text),
            );
            let mut about = if room.hosting {
                tr(
                    "Your room, it runs on this computer",
                    "Sizin odanız, bu bilgisayarda çalışır",
                )
                .to_owned()
            } else {
                right(room.role).to_owned()
            };
            if room.open {
                about.push_str(tr("  ·  this project", "  ·  bu proje"));
            }
            if room.waiting > 0 {
                about.push_str("  ·  ");
                about.push_str(&waiting(room.waiting));
            }
            paragraph(ui, &about);
            ui.horizontal_wrapped(|ui| {
                let back = if room.hosting {
                    tr("Open again", "Yeniden aç")
                } else {
                    tr("Return", "Geri dön")
                };
                let clicked = if room.open {
                    primary(ui, back, busy.is_none())
                } else {
                    let back = Button::new(back).min_size(vec2(70., 28.));
                    ui.add_enabled(busy.is_none(), back).clicked()
                };
                if clicked {
                    command = Some(Command::Return(room.id));
                }
                if ui.button(tr("Forget", "Unut")).clicked() {
                    form.ask = Some(Ask::Forget(room.id));
                }
            });
        });
    }
    command
}

/// First connection. The editor shows the room as soon as everything arrived.
pub(super) fn connecting(ui: &mut Ui, view: &View) -> Option<Command> {
    let mut command = None;
    ui.horizontal(|ui| {
        // A long wait must not redraw the editor all the time.
        if view.trouble.is_none() {
            ui.spinner();
        }
        let title = if view.hosting {
            tr("The room opens…", "Oda açılıyor…")
        } else {
            tr("Connecting to the room…", "Odaya bağlanılıyor…")
        };
        ui.label(RichText::new(title).color(theme().text));
    });
    if let Some(why) = &view.trouble {
        ui.label(RichText::new(feedback(why)).color(AMBER));
    } else if !view.hosting {
        paragraph(
            ui,
            tr(
                "The project opens by itself as soon as everything is here.",
                "Her şey gelince proje kendiliğinden açılır.",
            ),
        );
    }
    transfers(ui, view);
    ui.horizontal_wrapped(|ui| {
        if view.trouble.is_some() && ui.button(tr("Try now", "Şimdi dene")).clicked() {
            command = Some(Command::Retry);
        }
        if ui.button(tr("Cancel", "İptal")).clicked() {
            command = Some(Command::Leave);
        }
    });
    command
}

fn people(ui: &mut Ui, form: &mut Form, view: &View) -> Option<Command> {
    let mut command = None;
    let owner = view.role == Some(Role::Owner);
    let live = view.status == Status::Live;
    let wide = ui.available_width() > 430.;
    for member in &view.people {
        ui.push_id(member.id, |ui| {
            let mut about = overlay::about(member);
            if !member.online {
                about = tr("Not here", "Burada değil").into();
            }
            let mut controls = |ui: &mut Ui| {
                if !owner || member.me {
                    ui.label(
                        RichText::new(right(member.role))
                            .size(14.)
                            .color(theme().mid),
                    );
                    return;
                }
                ui.add_enabled_ui(live, |ui| {
                    let remove = RichText::new(tr("Remove", "Çıkar")).color(RED);
                    if ui.button(remove).clicked() {
                        form.ask = Some(Ask::Remove(member.id));
                    }
                    let mut role = member.role;
                    ComboBox::from_id_salt("role")
                        .width(172.)
                        .selected_text(right(role))
                        .show_ui(ui, |ui| {
                            for choice in [Role::Editor, Role::Viewer] {
                                ui.selectable_value(&mut role, choice, right(choice));
                            }
                        })
                        .response
                        .on_hover_text(tr("Permissions of {}", "{} için izinler").replacen(
                            "{}",
                            &member.name,
                            1,
                        ));
                    if role != member.role {
                        command = Some(Command::Role(member.id, role));
                    }
                });
            };
            if wide {
                let size = vec2(ui.available_width(), 42.);
                ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                    controls(ui);
                    // The rest of the row belongs to the name.
                    let rest = ui.available_rect_before_wrap();
                    portrait(ui, rest, member, (&about, theme().mid), 15.);
                });
            } else {
                let r = row(ui, 40.);
                portrait(ui, r, member, (&about, theme().mid), 15.);
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(12.);
                    controls(ui);
                });
            }
        });
    }
    ui.separator();
    caption(ui, tr("AI proposals", "YZ önerileri"));
    ui.add_enabled_ui(!view.view_only(), |ui| {
        let mut shared = view.share_previews;
        let text = tr(
            "Show my proposals in the scene before I approve them",
            "Önerilerimi, onaylamadan önce sahnede göster",
        );
        if ui.checkbox(&mut shared, text).changed() {
            command = Some(Command::SharePreviews(shared));
        }
    });
    if owner {
        ui.add_enabled_ui(live, |ui| {
            let mut open = view.open_previews;
            let text = tr(
                "People who only look around see proposals too",
                "Yalnızca izleyenler de önerileri görsün",
            );
            if ui.checkbox(&mut open, text).changed() {
                command = Some(Command::OpenPreviews(open));
            }
        });
    }
    paragraph(
        ui,
        tr(
            "Others see where you look, what you select and which object an AI request works on. Your chat, AI accounts, keys and credits never go to the room.",
            "Diğerleri nereye baktığınızı, ne seçtiğinizi ve YZ isteğinizin hangi nesneyle ilgili olduğunu görür. Sohbetiniz, YZ hesaplarınız, anahtarlarınız ve kredileriniz odaya hiç gönderilmez.",
        ),
    );
    command
}

/// Remaining time of an invitation.
fn span(minutes: u64) -> String {
    let (count, text) = match minutes {
        0..60 => (minutes, tr("{} min left", "{} dk kaldı")),
        60..2880 => (minutes / 60, tr("{} h left", "{} sa kaldı")),
        _ => (minutes / 1440, tr("{} days left", "{} gün kaldı")),
    };
    text.replacen("{}", &count.to_string(), 1)
}

fn lifetime(hours: u32) -> &'static str {
    match hours {
        0..=1 => tr("1 hour", "1 saat"),
        2..=24 => tr("1 day", "1 gün"),
        25..=168 => tr("1 week", "1 hafta"),
        _ => tr("30 days", "30 gün"),
    }
}

/// How the people behind the links get to this computer.
fn reachable(ui: &mut Ui, view: &View) {
    let reach = &view.reach;
    if !reach.network {
        ui.label(
            RichText::new(tr(
                "Only this computer can enter this room. For other people, close it and open a new room for your network.",
                "Bu odaya yalnızca bu bilgisayardan girilir. Başkaları için odayı kapatın ve ağınız için yeni bir oda açın.",
            ))
            .color(AMBER),
        );
        return;
    }
    let port = reach.port;
    match &view.address {
        Some(address) => {
            let text = tr(
                "In your network the link leads to {}. This works while this editor runs.",
                "Bağlantı ağınızda {} adresine götürür. Bu editör açık olduğu sürece çalışır.",
            );
            paragraph(ui, &text.replacen("{}", &format!("{address}:{port}"), 1));
        }
        None => {
            ui.label(
                RichText::new(tr(
                    "This computer is in no network right now, so nobody else can reach the room.",
                    "Bu bilgisayar şu anda bir ağa bağlı değil, odaya başka kimse ulaşamaz.",
                ))
                .color(AMBER),
            );
        }
    }
    if reach.host.is_empty() {
        CollapsingHeader::new(tr("Friends in another network", "Başka ağdaki arkadaşlar"))
            .id_salt("room_outside_help")
            .show(ui, |ui| {
                internet(ui, port);
                paragraph(
                    ui,
                    tr(
                        "You enter this address before you open a room.",
                        "Bu adresi odayı açmadan önce girersiniz.",
                    ),
                );
            });
    } else {
        let text = tr(
            "From another network it leads to {}. That works only if your router passes TCP port {} on to this computer or if you share a private network (VPN).",
            "Başka ağdan {} adresine götürür. Bu yalnızca modeminiz TCP {} portunu bu bilgisayara yönlendiriyorsa veya aynı özel ağdaysanız (VPN) çalışır.",
        );
        let place = format!("{}:{port}", reach.host);
        let text = text.replacen("{}", &place, 1);
        paragraph(ui, &text.replacen("{}", &port.to_string(), 1));
    }
}

fn invite(ui: &mut Ui, form: &mut Form, view: &View) -> Option<Command> {
    let mut command = None;
    if let Some(known) = &form.asked
        && let Some(link) = view.links.iter().find(|link| !known.contains(&link.id))
    {
        ui.ctx().copy_text(link.text.clone());
        form.copied = Some(link.id);
        form.asked = None;
    }
    let live = view.status == Status::Live;
    caption(
        ui,
        tr("What can the new person do?", "Yeni gelen ne yapabilsin?"),
    );
    ui.horizontal_wrapped(|ui| {
        for role in [Role::Editor, Role::Viewer] {
            ui.radio_value(&mut form.role, role, right(role));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("The link works for", "Bağlantının süresi"));
        ComboBox::from_id_salt("room_hours")
            .width(90.)
            .selected_text(lifetime(form.hours))
            .show_ui(ui, |ui| {
                for hours in HOURS {
                    ui.selectable_value(&mut form.hours, hours, lifetime(hours));
                }
            });
        ui.label(tr("and lets in", "Kişi sayısı"));
        let most = u8::try_from(MAX_ONLINE).unwrap_or(u8::MAX);
        ui.add(DragValue::new(&mut form.uses).range(1..=most));
        if !crate::locale::turkish() {
            ui.label(if form.uses == 1 { "person." } else { "people." });
        }
    });
    let reason = (!live).then_some("Wait until the room is connected.");
    if action(
        ui,
        tr("Create and copy link", "Bağlantı oluştur ve kopyala"),
        reason,
    ) {
        form.asked = Some(view.links.iter().map(|link| link.id).collect());
        form.copied = None;
        command = Some(Command::Invite {
            role: form.role,
            hours: form.hours,
            uses: form.uses,
        });
    }
    let copied = |id| view.links.iter().any(|link| link.id == id);
    if form.copied.is_some_and(copied) {
        let text = tr(
            "The link is in the clipboard. Send it only to the people you invite: whoever has it can enter, as with a password.",
            "Bağlantı panoya kopyalandı. Yalnızca davet ettiğiniz kişilere gönderin: parola gibidir, elinde olan girer.",
        );
        ui.label(RichText::new(text).size(14.).color(CYAN));
    } else {
        paragraph(
            ui,
            tr(
                "A link is like a password: whoever has it can enter. Send it only to the people you invite.",
                "Bağlantı parola gibidir: elinde olan girer. Yalnızca davet ettiğiniz kişilere gönderin.",
            ),
        );
    }
    reachable(ui, view);
    if view.links.is_empty() {
        return command;
    }
    ui.separator();
    caption(ui, tr("Links that still work", "Hâlâ geçerli bağlantılar"));
    for link in view.links.iter().rev() {
        ui.push_id(link.id, |ui| {
            let uses = match link.uses {
                1 => tr("for 1 person", "1 kişilik").to_owned(),
                n => tr("for {} people", "{} kişilik").replacen("{}", &n.to_string(), 1),
            };
            let about = format!("{}  ·  {}  ·  {uses}", right(link.role), span(link.minutes));
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(about).size(14.));
                let copy = if form.copied == Some(link.id) {
                    tr("Copied", "Kopyalandı")
                } else {
                    tr("Copy link", "Bağlantıyı kopyala")
                };
                if ui.button(copy).clicked() {
                    ui.ctx().copy_text(link.text.clone());
                    form.copied = Some(link.id);
                }
                let withdraw = Button::new(tr("Withdraw", "Geri çek"));
                if ui.add_enabled(live, withdraw).clicked() {
                    command = Some(Command::Revoke(link.id));
                }
            });
        });
    }
    command
}

/// One edit in a sentence.
fn sentence(view: &View, recent: &Recent) -> String {
    let who = view.person(recent.who);
    let who = who.map_or_else(|| tr("Someone", "Biri"), |person| person.name.as_str());
    let template = match recent.what {
        What::Settings => tr(
            "{who} changed the project settings",
            "{who} proje ayarlarını değiştirdi",
        ),
        _ if recent.name.is_empty() => tr("{who} changed the project", "{who} projeyi değiştirdi"),
        What::Added => tr("{who} added {item}", "{who} ekledi: {item}"),
        What::Deleted => tr("{who} deleted {item}", "{who} sildi: {item}"),
        What::Moved => tr("{who} moved {item}", "{who} taşıdı: {item}"),
        What::Changed => tr("{who} changed {item}", "{who} değiştirdi: {item}"),
        What::Light => tr(
            "{who} changed the sun in {item}",
            "{who} güneşi değiştirdi: {item}",
        ),
        What::File => tr(
            "{who} changed the file {item}",
            "{who} dosyayı değiştirdi: {item}",
        ),
        What::Scene => tr(
            "{who} changed the scene {item}",
            "{who} sahneyi değiştirdi: {item}",
        ),
    };
    let mut line = put(template, who, &recent.name);
    if recent.count > 1 && !recent.name.is_empty() {
        let more = tr(" and {} more", " ve {} öğe daha");
        line.push_str(&more.replacen("{}", &(recent.count - 1).to_string(), 1));
    }
    line
}

/// How long ago something happened.
fn ago(seconds: u64) -> String {
    let (count, text) = match seconds {
        0..60 => return tr("just now", "az önce").into(),
        60..3600 => (seconds / 60, tr("{} min ago", "{} dk önce")),
        3600..86_400 => (seconds / 3600, tr("{} h ago", "{} sa önce")),
        _ => (seconds / 86_400, tr("{} days ago", "{} gün önce")),
    };
    text.replacen("{}", &count.to_string(), 1)
}

fn recent(ui: &mut Ui, view: &View) {
    if view.recent.is_empty() {
        paragraph(
            ui,
            tr(
                "Nothing has changed since you entered. Edits of everyone appear here.",
                "Siz girdiğinizden beri bir şey değişmedi. Herkesin düzenlemeleri burada görünür.",
            ),
        );
    }
    ui.spacing_mut().item_spacing.y = 2.;
    for recent in &view.recent {
        let size = vec2(ui.available_width(), 25.);
        let (r, hit) = ui.allocate_exact_size(size, egui::Sense::hover());
        let color = view.person(recent.who).map_or(theme().mid, |p| p.color);
        ui.painter()
            .circle_filled(r.left_center() + vec2(8., 0.), 4.5, color);
        let time = ui.painter().text(
            r.right_center(),
            egui::Align2::RIGHT_CENTER,
            ago(recent.age),
            FontId::proportional(13.),
            theme().mid,
        );
        let start = r.left_center() + vec2(21., 0.);
        let text = sentence(view, recent);
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
        fit(
            ui,
            start,
            time.left() - start.x - 10.,
            RichText::new(text).size(14.).color(theme().text),
        );
    }
}

/// Something that cannot be taken back needs a second answer. None while the person thinks
/// about it, and an answer without a command when everything stays as it is.
fn question(ui: &mut Ui, ask: Ask, view: &View) -> Option<Option<Command>> {
    let (title, text, confirm, command) = match ask {
        Ask::Remove(id) => {
            let Some(person) = view.person(id) else {
                return Some(None);
            };
            (
                tr("Remove {} from the room?", "{} odadan çıkarılsın mı?")
                    .replacen("{}", &person.name, 1),
                tr(
                    "The connection ends at once, and the invitation of this person stops working. Their copy of the project stays on their computer.",
                    "Bağlantısı hemen kesilir ve kullandığı davet geçersiz olur. Projenin kendi bilgisayarındaki kopyası kalır.",
                )
                .to_owned(),
                tr("Remove", "Çıkar"),
                Command::Remove(id),
            )
        }
        Ask::Forget(id) => {
            let Some(room) = view.rooms.iter().find(|room| room.id == id) else {
                return Some(None);
            };
            let mut text = if room.hosting {
                tr(
                    "Its keys are deleted from this computer, and nobody can enter it again. The project stays.",
                    "Odanın anahtarları bu bilgisayardan silinir, odaya bir daha kimse giremez. Proje kalır.",
                )
            } else {
                tr(
                    "Your key for it is deleted from this computer. To enter again you need a new invitation. Your copy of the project stays.",
                    "Odanın sizdeki anahtarı bu bilgisayardan silinir. Yeniden girmek için yeni bir davet gerekir. Projenin sizdeki kopyası kalır.",
                )
            }
            .to_owned();
            if room.waiting > 0 {
                text.push(' ');
                text.push_str(tr(
                    "Edits that did not arrive yet stay in your copy only.",
                    "Henüz ulaşmayan düzenlemeler yalnızca sizin kopyanızda kalır.",
                ));
            }
            (
                tr("Forget the room {}?", "{} odası unutulsun mu?").replacen(
                    "{}",
                    self::title(&room.name),
                    1,
                ),
                text,
                tr("Forget", "Unut"),
                Command::Forget(id),
            )
        }
        Ask::Close => (
            tr("Close the room?", "Oda kapatılsın mı?").to_owned(),
            closing(view.guests(), false),
            tr("Close the room", "Odayı kapat"),
            Command::Leave,
        ),
    };
    ui.label(heading(ui, &title, 19.));
    paragraph(ui, &text);
    let mut answer = None;
    ui.horizontal_wrapped(|ui| {
        let confirm = Button::new(RichText::new(confirm).color(RED)).min_size(vec2(70., 28.));
        if ui.add(confirm).clicked() {
            answer = Some(Some(command));
        }
        let cancel = Button::new(tr("Cancel", "İptal")).min_size(vec2(70., 28.));
        if ui.add(cancel).clicked() {
            answer = Some(None);
        }
    });
    answer
}

/// What happens to the others when a room closes.
pub(crate) fn closing(guests: usize, informal: bool) -> String {
    let first = match guests {
        0 => String::new(),
        1 => tr(
            "1 person loses the connection.",
            "1 kişinin bağlantısı kesilir.",
        )
        .into(),
        n => tr(
            "{} people lose the connection.",
            "{} kişinin bağlantısı kesilir.",
        )
        .replacen("{}", &n.to_string(), 1),
    };
    let rest = tr(
        "Everyone keeps a copy of the project. When you open the room again, the same people can return.",
        if informal {
            "Herkeste projenin bir kopyası kalır. Odayı yeniden açtığında aynı kişiler geri dönebilir."
        } else {
            "Herkeste projenin bir kopyası kalır. Odayı yeniden açtığınızda aynı kişiler geri dönebilir."
        },
    );
    format!("{first} {rest}").trim_start().to_owned()
}

/// Parts of the dialog side by side, or as a list in a narrow window.
fn tabs(ui: &mut Ui, pages: &[Page], current: &mut Page) {
    let font = FontId::proportional(15.);
    let width = |ui: &Ui, page: Page| {
        let text = page.title().to_owned();
        let text = ui
            .painter()
            .layout_no_wrap(text, font.clone(), theme().text);
        text.size().x + 26.
    };
    let needed: f32 = pages.iter().map(|&page| width(ui, page)).sum();
    if needed > ui.available_width() {
        ComboBox::from_id_salt("room_page")
            .width(ui.available_width())
            .selected_text(current.title())
            .show_ui(ui, |ui| {
                for &page in pages {
                    ui.selectable_value(current, page, page.title());
                }
            });
        return;
    }
    let bar = row(ui, 38.);
    line(ui.painter(), bar, bar.bottom());
    let mut x = bar.left();
    for &page in pages {
        let size = vec2(width(ui, page), bar.height());
        let r = Rect::from_min_size(pos2(x, bar.top()), size);
        x = r.right();
        let hit = click(ui, r, ("tab", page as u8));
        if hit.clicked() {
            *current = page;
        }
        let on = *current == page;
        hit.widget_info(|| {
            let kind = WidgetType::SelectableLabel;
            WidgetInfo::selected(kind, ui.is_enabled(), on, page.title())
        });
        let p = ui.painter();
        if hit.hovered() || hit.has_focus() {
            p.rect_filled(r.shrink2(vec2(1., 4.)), 6, theme().inset);
        }
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            page.title(),
            font.clone(),
            if on { CYAN } else { theme().text },
        );
        if on {
            let under = r.bottom() - 1.;
            p.hline(r.shrink2(vec2(8., 0.)).x_range(), under, (2., CYAN));
        }
    }
}

/// Parts that fit the state of the room, and the one that helps most right now.
fn pages(view: &View, editor: bool) -> (&'static [Page], Page) {
    if view.status == Status::Alone {
        let mine = view.rooms.iter().any(|room| room.open);
        return if editor {
            let first = if mine { Page::Rooms } else { Page::Share };
            (&[Page::Share, Page::Join, Page::Rooms], first)
        } else {
            (&[Page::Join, Page::Rooms], Page::Join)
        };
    }
    if view.role != Some(Role::Owner) {
        return (&[Page::People, Page::Recent], Page::People);
    }
    let alone = view.people.len() < 2;
    let first = if alone { Page::Invite } else { Page::People };
    (&[Page::People, Page::Invite, Page::Recent], first)
}

impl Panels {
    /// Everything that a person decides about a room.
    pub(crate) fn room_dialog(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let view = &model.home.room;
        let form = &mut self.room.form;
        let screen = ui.ctx().content_rect().size();
        ui.set_width((screen.x - 68.).clamp(230., 620.));
        // The size of the list below comes from the screen, not from the last page.
        ui.set_max_height(screen.y);
        crate::hub::typography(ui);
        for style in [TextStyle::Body, TextStyle::Button] {
            let font = FontId::proportional(15.);
            ui.style_mut().text_styles.insert(style, font);
        }
        ui.visuals_mut().weak_text_color = Some(theme().mid);
        let spacing = ui.spacing_mut();
        spacing.scroll.dormant_handle_opacity = 0.65;
        spacing.button_padding = vec2(12., 5.);
        spacing.interact_size.y = 28.;
        spacing.item_spacing = vec2(9., 8.);

        let r = row(ui, 32.);
        // The name of a room arrives with the first answer.
        let name = if view.status == Status::Alone || view.role.is_none() && view.name.is_empty() {
            tr("Work together", "Birlikte çalışın")
        } else {
            title(&view.name)
        };
        let name = heading(ui, name, 22.);
        fit(ui, r.left_center(), r.width() - 44., name);
        let close = Rect::from_center_size(r.right_center() - vec2(16., 0.), vec2(32., 32.));
        let close = button(ui, close, "dismiss", Icon::Close, "", false);
        close.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tr("Close", "Kapat")));
        if close
            .on_hover_text(tr("Close (Esc)", "Kapat (Esc)"))
            .clicked()
        {
            ui.close();
        }
        if view.role.is_some() {
            let r = row(ui, 20.);
            dot(ui.painter(), r.left_center() + vec2(6., 0.), view.status);
            let text = RichText::new(status_text(view))
                .size(14.)
                .color(theme().mid);
            fit(ui, r.left_center() + vec2(20., 0.), r.width() - 20., text);
        }
        if let Some(notice) = &view.notice {
            let color = if notice.failed { RED } else { CYAN };
            ui.label(RichText::new(feedback(&notice.text)).color(color));
        }

        if let Some(ask) = form.ask {
            if let Some(answer) = question(ui, ask, view) {
                form.ask = None;
                self.room.command = answer;
            }
            return;
        }
        if view.status != Status::Alone {
            // The invitation did its work.
            form.clear_link(ui.ctx());
        }
        if view.status != Status::Alone && view.role.is_none() {
            let wish = connecting(ui, view);
            self.room.command = wish.or(self.room.command.take());
            return;
        }

        let (pages, first) = pages(view, model.home.screen == Screen::Editor);
        let before = form.page.filter(|page| pages.contains(page));
        let mut page = before.unwrap_or(first);
        tabs(ui, pages, &mut page);
        if page == Page::Join && before != Some(page) {
            form.focus = true;
        }
        form.page = Some(page);

        let mut command = None;
        let inside = view.role.is_some();
        // The frame, the space around it and the line with the way out.
        let footer = if inside || page == Page::Share {
            122.
        } else {
            70.
        };
        let height = (screen.y - ui.min_rect().height() - footer).clamp(60., 480.);
        let busy = blocked(model);
        ScrollArea::vertical()
            .id_salt(("room", page as u8))
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 10.);
                if inside && view.status != Status::Live {
                    command = lost(ui, view);
                    ui.separator();
                }
                let wish = match page {
                    Page::Share => {
                        share(ui, form, view);
                        None
                    }
                    Page::Join => join(ui, form, view, busy),
                    Page::Rooms => rooms(ui, form, view, busy),
                    Page::People => people(ui, form, view),
                    Page::Invite => invite(ui, form, view),
                    Page::Recent => {
                        recent(ui, view);
                        None
                    }
                };
                command = wish.or(command.take());
            });
        if page == Page::Share {
            ui.separator();
            command = start(ui, form, busy);
        }
        if inside {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let (leave, note) = if view.hosting {
                    (
                        tr("Close the room", "Odayı kapat"),
                        tr(
                            "The room is open while this editor runs.",
                            "Oda, bu editör çalıştığı sürece açıktır.",
                        ),
                    )
                } else {
                    (
                        tr("Leave the room", "Odadan ayrıl"),
                        tr(
                            "Your copy of the project stays.",
                            "Projenin sizdeki kopyası kalır.",
                        ),
                    )
                };
                if ui.button(leave).clicked() {
                    if view.guests() > 0 {
                        form.ask = Some(Ask::Close);
                    } else {
                        command = Some(Command::Leave);
                    }
                }
                paragraph(ui, note);
            });
        }
        if command.is_some() {
            self.room.command = command;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_use_the_largest_fitting_unit() {
        assert_eq!(span(1), "1 min left");
        assert_eq!(span(59), "59 min left");
        assert_eq!(span(60), "1 h left");
        assert_eq!(span(24 * 60), "24 h left");
        assert_eq!(span(7 * 1440), "7 days left");
        assert_eq!(ago(0), "just now");
        assert_eq!(ago(61), "1 min ago");
        assert_eq!(ago(7300), "2 h ago");
        assert_eq!(ago(200_000), "2 days ago");
    }

    #[test]
    fn a_closed_room_names_the_people_who_lose_the_connection() {
        assert!(closing(0, false).starts_with("Everyone"));
        assert!(closing(1, false).starts_with("1 person loses"));
        assert!(closing(3, true).starts_with("3 people lose"));
    }

    #[test]
    fn the_first_own_room_is_open_for_the_network() {
        let mut view = View::default();
        assert_eq!(
            first_reach(&view),
            Reach {
                network: true,
                host: String::new(),
                port: PORT
            }
        );
        view.reach.port = 5000;
        view.rooms.push(Known {
            id: Uuid::from_u128(1),
            name: "Pine Ridge".into(),
            hosting: true,
            role: Role::Owner,
            open: false,
            waiting: 0,
        });
        let reach = first_reach(&view);
        assert!(!reach.network && reach.port == 5000);
    }
}
