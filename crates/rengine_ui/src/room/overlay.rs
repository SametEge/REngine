//! The room outside its dialog: the button in the header, who is here, a lost connection and
//! edits that did not fit the work of someone else.

use std::time::Duration;

use egui::{
    Button, Color32, Frame, Rect, RichText, ScrollArea, Sense, StrokeKind, Ui, UiBuilder,
    WidgetInfo, WidgetType, pos2, vec2,
};

use super::{dialog::Page, *};
use crate::{
    PanelModel, Panels,
    assistant::primary,
    controls::{label, *},
    panels::Dialog,
};

/// Width of the card with the people.
const PEOPLE: f32 = 236.;
/// Width of the other cards while there is enough space.
const NOTE: f32 = 430.;
/// Most lost connections come back within this time, in seconds.
const PATIENCE: f64 = 0.6;

/// Space for the room in the header.
pub(crate) fn button_width(view: &View, compact: bool) -> f32 {
    match (view.status == Status::Alone, compact) {
        (true, false) => 83.,
        (true, true) => 35.,
        (false, false) => 114.,
        (false, true) => 54.,
    }
}

/// State of the room in a few words, for the header button.
fn summary(view: &View) -> String {
    let count = view.online().count().to_string();
    let line = match view.status {
        Status::Alone => {
            return tr(
                "Work on this project with others",
                "Bu projede başkalarıyla birlikte çalışın",
            )
            .into();
        }
        Status::Connecting => tr("Connecting to the room…", "Odaya bağlanılıyor…").into(),
        Status::Live => {
            tr("People in the room: {}", "Odadaki kişi sayısı: {}").replacen("{}", &count, 1)
        }
        Status::Away if view.waiting > 0 => format!(
            "{}  ·  {}",
            tr("No connection to the room", "Odayla bağlantı yok"),
            waiting(view.waiting)
        ),
        Status::Away => tr("No connection to the room", "Odayla bağlantı yok").into(),
    };
    if view.view_only() {
        let limit = tr("You can only look around.", "Yalnızca izleyebilirsiniz.");
        return format!("{line}\n{limit}");
    }
    line
}

/// Connection and own permissions, for the dialog.
pub(super) fn status_text(view: &View) -> String {
    let mut text = match view.status {
        Status::Live => tr("Connected", "Bağlı"),
        Status::Connecting => tr("Connecting…", "Bağlanıyor…"),
        Status::Alone | Status::Away => tr("No connection", "Bağlantı yok"),
    }
    .to_owned();
    if let Some(time) = view.latency.filter(|_| !view.hosting) {
        text.push_str(&format!("  ·  {time} ms"));
    }
    if let Some(role) = view.role {
        text.push_str("  ·  ");
        text.push_str(right(role));
    }
    text
}

/// What someone does, or where. Empty for someone who looks around in the same scene.
pub(super) fn about(member: &Member) -> String {
    let doing = doing(
        member.activity,
        member.subject.as_deref(),
        crate::locale::turkish(),
    );
    let place = member
        .elsewhere
        .as_ref()
        .map(|scene| tr("in scene {}", "{} sahnesinde").replacen("{}", scene, 1));
    match (doing.is_empty(), place) {
        (_, None) => doing,
        (true, Some(place)) => place,
        (false, Some(place)) => format!("{doing}  ·  {place}"),
    }
}

/// Card above the scene. It keeps clicks and drags away from the objects below.
fn card(ui: &mut Ui, id: &str, bounds: Rect, edge: Color32, content: impl FnOnce(&mut Ui)) -> Rect {
    let builder = UiBuilder::new()
        .id_salt(id)
        .max_rect(bounds)
        .sense(Sense::click_and_drag());
    let mut child = ui.new_child(builder);
    child.set_clip_rect(bounds.expand(2.).intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(7., 6.);
    let frame = Frame::new()
        .fill(theme().panel)
        .stroke((1., edge))
        .corner_radius(9)
        .inner_margin(10);
    let shown = frame.show(&mut child, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
    shown.response.rect
}

/// Card with something to read or to decide. It scrolls where the scene is too low for it.
fn note(ui: &mut Ui, id: &str, bounds: Rect, edge: Color32, content: impl FnOnce(&mut Ui)) -> Rect {
    let height = (bounds.height() - 24.).max(40.);
    card(ui, id, bounds, edge, |ui| {
        ScrollArea::vertical()
            .id_salt(id)
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, content);
    })
}

/// A lost connection: why, what waits, and a way to try at once.
pub(super) fn lost(ui: &mut Ui, view: &View) -> Option<Command> {
    let mut command = None;
    let title = if view.status == Status::Connecting {
        tr("Connecting to the room…", "Odaya bağlanılıyor…")
    } else {
        tr("No connection to the room", "Odayla bağlantı yok")
    };
    ui.label(RichText::new(title).size(15.).strong().color(AMBER));
    if let Some(why) = &view.trouble {
        ui.label(crate::locale::feedback(why));
    }
    let next = if view.view_only() {
        tr(
            "You see the last state. Newer edits arrive as soon as the room is back.",
            "Son durumu görüyorsunuz. Yeni düzenlemeler oda geri gelince ulaşır.",
        )
    } else if view.waiting > 0 {
        tr(
            "They go out by themselves as soon as the room is back. You can go on.",
            "Oda geri gelince kendiliğinden gönderilir. Çalışmaya devam edebilirsiniz.",
        )
    } else {
        tr(
            "You can go on. Your edits wait until the room is back.",
            "Çalışmaya devam edebilirsiniz. Düzenlemeleriniz oda geri gelene kadar bekler.",
        )
    };
    if view.waiting > 0 {
        ui.label(waiting(view.waiting));
    }
    ui.label(RichText::new(next).color(theme().mid));
    if ui.button(tr("Try now", "Şimdi dene")).clicked() {
        command = Some(Command::Retry);
    }
    command
}

/// Readable name of a stored field that two people changed.
fn field(name: &str) -> &'static str {
    match name {
        "name" => tr("name", "ad"),
        "shape" => tr("shape", "şekil"),
        "color" => tr("color", "renk"),
        "gameplay" => tr("game rule", "oyun kuralı"),
        "transform.translation" => tr("position", "konum"),
        "transform.rotation" => tr("rotation", "döndürme"),
        "transform.scale" | "scale" => tr("scale", "ölçek"),
        "components.parent" => tr("parent", "üst nesne"),
        "components.hidden" => tr("visibility", "görünürlük"),
        "components.locked" => tr("lock", "kilit"),
        "components.empty" | "components.camera" | "components.light" | "components.hud"
        | "kind" => tr("type", "tür"),
        "components.collider" | "components.walkable" => tr("obstacle", "engel"),
        "components.texture" => tr("texture", "doku"),
        "components.sound" => tr("sound", "ses"),
        "illuminance_lux" => tr("sun intensity", "güneş şiddeti"),
        "azimuth_degrees" | "elevation_degrees" => tr("sun direction", "güneş yönü"),
        "source" | "digest" => tr("file content", "dosya içeriği"),
        "z_up" => tr("up axis", "yukarı ekseni"),
        "preserve_tint" => tr("tint", "renk tonu"),
        "looped" => tr("repeat", "tekrar"),
        "gain_db" => tr("volume", "ses düzeyi"),
        "startup" => tr("first scene", "başlangıç sahnesi"),
        _ => tr("settings", "ayarlar"),
    }
}

/// What stood in the way of an own edit, and what follows from it.
fn reason(view: &View, card: &Card) -> (String, String) {
    let who = card.by.and_then(|id| view.person(id));
    let who = who.map_or_else(|| tr("Someone", "Biri"), |person| &person.name);
    let nameless = card.item.is_empty();
    let item = card.item.as_str();
    let title = match (&card.why, nameless) {
        (Why::Fields(_), false) => tr(
            "{who} changed {item} at the same time",
            "{who}, {item} öğesini aynı anda değiştirdi",
        ),
        (Why::Fields(_), true) => tr(
            "{who} changed the same thing at the same time",
            "{who} aynı şeyi aynı anda değiştirdi",
        ),
        (Why::Gone, false) => tr("{who} deleted {item}", "{who}, {item} öğesini sildi"),
        (Why::Gone, true) => tr(
            "{who} deleted what you edited",
            "{who} düzenlediğiniz öğeyi sildi",
        ),
        (Why::Exists, false) => tr("{item} exists already", "{item} zaten var"),
        (Why::Exists, true) => tr("This exists already", "Bu zaten var"),
        (Why::InUse, false) => tr("{item} is still in use", "{item} hâlâ kullanılıyor"),
        (Why::InUse, true) => tr("This is still in use", "Bu hâlâ kullanılıyor"),
        (Why::Locked, false) => tr("{item} is locked", "{item} kilitli"),
        (Why::Locked, true) => tr("This is locked", "Bu kilitli"),
    };
    let detail = match &card.why {
        Why::Fields(fields) => {
            let mut names: Vec<_> = vec![];
            for name in fields.iter().map(|name| field(name)) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            match names.len() {
                0 => tr("Your edit was not applied.", "Düzenlemeniz uygulanmadı.").into(),
                n => {
                    let more = if n > 4 { "…" } else { "" };
                    let list = format!("{}{more}", names[..n.min(4)].join(", "));
                    // The own edit can also be the removal of the whole object.
                    tr(
                        "Your edit was not applied. It touches: {}",
                        "Düzenlemeniz uygulanmadı. Şunlara dokunuyor: {}",
                    )
                    .replacen("{}", &list, 1)
                }
            }
        }
        Why::Gone => tr(
            "Your edit was not applied. “Use mine” brings it back with your changes.",
            "Düzenlemeniz uygulanmadı. “Benimkini kullan” onu değişikliklerinizle geri getirir.",
        )
        .into(),
        Why::Exists => tr(
            "Your edit was not applied. “Use mine” puts your version in its place.",
            "Düzenlemeniz uygulanmadı. “Benimkini kullan” onun yerine sizin sürümünüzü koyar.",
        )
        .into(),
        Why::InUse => tr(
            "Something of the others needs it, so your edit was not applied.",
            "Diğerlerinin yaptığı bir şey onu kullanıyor, bu yüzden düzenlemeniz uygulanmadı.",
        )
        .into(),
        Why::Locked => tr(
            "Your edit was not applied. Unlock it first, then repeat the edit.",
            "Düzenlemeniz uygulanmadı. Önce kilidini açın, sonra düzenlemeyi yineleyin.",
        )
        .into(),
    };
    (put(title, who, item), detail)
}

/// Fill in both names in one pass. A name can contain anything, also a placeholder.
pub(super) fn put(template: &str, who: &str, item: &str) -> String {
    let mut text = String::new();
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        let (before, tail) = rest.split_at(at);
        text.push_str(before);
        rest = if let Some(tail) = tail.strip_prefix("{who}") {
            text.push_str(who);
            tail
        } else if let Some(tail) = tail.strip_prefix("{item}") {
            text.push_str(item);
            tail
        } else {
            // Any other brace is plain text.
            text.push('{');
            &tail[1..]
        };
    }
    text.push_str(rest);
    text
}

/// An own edit that did not fit newer work of someone else.
fn decision(ui: &mut Ui, view: &View, card: &Card) -> Option<Command> {
    let mut command = None;
    let (title, detail) = reason(view, card);
    ui.label(RichText::new(title).size(15.).color(theme().text));
    ui.label(RichText::new(detail).color(theme().mid));
    let count = |one: &'static str, many: &str, n: usize| match n {
        1 => one.to_owned(),
        n => many.replacen("{}", &n.to_string(), 1),
    };
    if card.more > 0 {
        ui.weak(count(
            tr(
                "1 more item of the same edit",
                "Aynı düzenlemede 1 öğe daha",
            ),
            tr(
                "{} more items of the same edit",
                "Aynı düzenlemede {} öğe daha",
            ),
            card.more,
        ));
    }
    if card.behind > 0 {
        ui.weak(count(
            tr(
                "1 more edit waits for your decision",
                "1 düzenleme daha kararınızı bekliyor",
            ),
            tr(
                "{} more edits wait for your decision",
                "{} düzenleme daha kararınızı bekliyor",
            ),
            card.behind,
        ));
    }
    ui.horizontal_wrapped(|ui| {
        if !card.replaceable {
            if ui.button(tr("Got it", "Anladım")).clicked() {
                command = Some(Command::Settle(false));
            }
            return;
        }
        if primary(ui, tr("Use mine", "Benimkini kullan"), true) {
            command = Some(Command::Settle(true));
        }
        let keep = Button::new(tr("Keep theirs", "Onunki kalsın"));
        if ui.add(keep.min_size(vec2(70., 28.))).clicked() {
            command = Some(Command::Settle(false));
        }
    });
    command
}

/// Color, name and activity of a person in the given part of a row.
pub(super) fn portrait(ui: &Ui, r: Rect, member: &Member, about: (&str, Color32), size: f32) {
    let (about, color) = about;
    let middle = r.center().y - if about.is_empty() { 0. } else { size * 0.54 };
    let mark = pos2(r.left() + 9., middle);
    let p = ui.painter();
    if member.online {
        p.circle_filled(mark, 5., member.color);
    } else {
        p.circle_stroke(mark, 4., (1.5, member.color));
    }
    let start = r.left() + 21.;
    let width = r.right() - start - 4.;
    let name = if member.me {
        format!("{} {}", member.name, tr("(you)", "(siz)"))
    } else {
        member.name.clone()
    };
    let hidden = if member.online {
        theme().text
    } else {
        theme().mid
    };
    let name = RichText::new(name).size(size).color(hidden);
    fit(ui, pos2(start, middle), width, name);
    if !about.is_empty() {
        let about = RichText::new(about).size(size - 1.5).color(color);
        let line = r.center().y + size * 0.62;
        fit(ui, pos2(start, line), width, about);
    }
}

/// One person in the card. A click goes to them.
fn person(ui: &mut Ui, view: &View, member: &Member) -> Option<Command> {
    let following = view.following == Some(member.id);
    let about = if following {
        tr("You follow this view", "Görünümünü izliyorsunuz").into()
    } else if member.me && view.view_only() {
        tr("You can only look around", "Yalnızca izleyebilirsiniz").into()
    } else {
        about(member)
    };
    let r = row(ui, if about.is_empty() { 27. } else { 40. });
    let mut command = None;
    let mut edge = r.right() - 4.;
    if !member.me {
        let title = tr("Go to {}", "Yanına git: {}").replacen("{}", &member.name, 1);
        let hit = click(ui, r, "visit");
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &title));
        if hit.hovered() || hit.has_focus() {
            ui.painter().rect_filled(r, 5, HOVER);
        }
        let mut hint = title.clone();
        if !about.is_empty() {
            hint = format!("{hint}\n{}  ·  {about}", member.name);
        }
        if hit.on_hover_text(hint).clicked() {
            command = Some(Command::Visit(member.id));
        }
        let peeking = view.peek == Some(member.id);
        let follow = if following {
            tr("Stop following", "İzlemeyi bırak")
        } else {
            tr(
                "Follow this view. Moving your own camera stops it.",
                "Görünümünü izle. Kendi kameranızı oynatınca durur.",
            )
        };
        let peek = if peeking {
            tr("Hide the AI proposal", "YZ önerisini gizle")
        } else {
            tr(
                "Show the AI proposal in the scene",
                "YZ önerisini sahnede göster",
            )
        };
        let choose = |on: bool| (!on).then_some(member.id);
        for (shown, symbol, on, tip, next) in [
            (
                true,
                Icon::Focus,
                following,
                follow,
                Command::Follow(choose(following)),
            ),
            (
                member.proposal > 0,
                Icon::Eye,
                peeking,
                peek,
                Command::Peek(choose(peeking)),
            ),
        ] {
            if !shown {
                continue;
            }
            let b = Rect::from_center_size(pos2(edge - 12., r.center().y), vec2(25., 25.));
            edge = b.left() - 2.;
            let hit = click(ui, b, tip);
            hit.widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), on, tip));
            let p = ui.painter();
            if on || hit.hovered() || hit.has_focus() {
                p.rect_filled(b, 5, if on { ACTIVE } else { theme().inset });
            }
            icon(
                p,
                b.center(),
                15.,
                symbol,
                if on { CYAN } else { theme().mid },
            );
            if hit.on_hover_text(tip).clicked() {
                command = Some(next);
            }
        }
    }
    let color = if following { CYAN } else { theme().mid };
    let rest = Rect::from_min_max(r.min, pos2(edge, r.bottom()));
    portrait(ui, rest, member, (&about, color), 13.5);
    command
}

/// Files on their way.
pub(super) fn transfers(ui: &mut Ui, view: &View) {
    for (transfer, title) in [
        (
            view.downloads,
            tr("Receiving files: {}", "Alınan dosya: {}"),
        ),
        (
            view.uploads,
            tr("Sending files: {}", "Gönderilen dosya: {}"),
        ),
    ] {
        let Some((percent, files)) = transfer else {
            continue;
        };
        let r = row(ui, 23.);
        let p = ui.painter();
        let line = title.replacen("{}", &files.to_string(), 1);
        label(p, r.left_center() - vec2(0., 3.), &line, 12., theme().mid);
        p.text(
            r.right_center() - vec2(0., 3.),
            egui::Align2::RIGHT_CENTER,
            if crate::locale::turkish() {
                format!("%{percent}")
            } else {
                format!("{percent}%")
            },
            FontId::proportional(12.),
            theme().mid,
        );
        let bar = Rect::from_min_max(pos2(r.left(), r.bottom() - 4.), r.max);
        p.rect_filled(bar, 2, theme().inset);
        let mut done = bar;
        done.set_width(bar.width() * f32::from(percent.min(100)) / 100.);
        p.rect_filled(done, 2, CYAN);
    }
}

impl Panels {
    /// Button in the header: the connection, and how many people are here.
    pub(crate) fn room_button(&mut self, ui: &Ui, r: Rect, view: &View, compact: bool) {
        let summary = summary(view);
        let response = if view.status == Status::Alone {
            let title = if compact { "" } else { tr("Room", "Oda") };
            button(ui, r, "room", Icon::Users, title, false)
        } else {
            let response = click(ui, r, "room");
            let hot = response.hovered() || response.has_focus();
            let away = view.status == Status::Away;
            let p = ui.painter();
            let fill = if hot { HOVER } else { theme().panel };
            let edge = (1., if away { AMBER } else { theme().border });
            p.rect(r, 6, fill, edge, StrokeKind::Inside);
            let middle = r.center().y;
            let symbol = pos2(r.left() + 16., middle);
            icon(p, symbol, 16., Icon::Users, theme().text);
            // A gap around the sign keeps it apart from the lines of the icon.
            let sign = symbol + vec2(9., -7.);
            p.circle_filled(sign, 6.5, fill);
            dot(p, sign, view.status);
            let count = view.online().count();
            let title = match (view.status, compact) {
                (Status::Live, true) => count.to_string(),
                (Status::Live, false) => format!("{}  ·  {count}", tr("Room", "Oda")),
                (Status::Away, true) => "!".into(),
                (Status::Away, false) => tr("Offline", "Bağlantı yok").into(),
                (_, true) => "…".into(),
                (_, false) => tr("Connecting…", "Bağlanıyor…").into(),
            };
            let color = if away { AMBER } else { theme().text };
            let title = RichText::new(title).size(13.).color(color);
            fit(ui, pos2(r.left() + 34., middle), r.width() - 38., title);
            response
        };
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &summary));
        if response.on_hover_text(summary).clicked() {
            self.dialog = Some(Dialog::Room);
        }
    }

    /// Everything the room shows above the scene.
    pub(crate) fn room_overlay(&mut self, ui: &mut Ui, area: Rect, model: &PanelModel<'_>) {
        let view = &model.home.room;
        if view.status == Status::Alone {
            self.room.lost = None;
            return;
        }
        let mut command = None;
        let left = area.left() + 12.;
        let mut top = area.top() + 52.;
        if crate::panels::tools_below(area, model) {
            top += 38.;
        }
        // The lowest line belongs to the hints.
        let bottom = area.bottom() - 48.;
        let beside = area.width() >= PEOPLE + 36. + 330.;
        let late = self.late(ui, view);
        if !model.playing && (late || view.card.is_some()) {
            let side = if beside { PEOPLE + 12. } else { 0. };
            let width = (area.width() - 24. - side).min(NOTE);
            let x = if beside {
                (area.center().x - width * 0.5).max(left + side)
            } else {
                left
            };
            let mut y = top;
            let bounds =
                |y: f32| Rect::from_min_max(pos2(x, y), pos2(x + width, area.bottom() - 8.));
            // In a low window the decision matters more. The header shows the connection.
            let short = view.card.is_some() && bottom - top < 230.;
            if late && !short {
                let shown = note(ui, "room_connection", bounds(y), AMBER, |ui| {
                    command = if view.role.is_some() {
                        lost(ui, view)
                    } else {
                        super::dialog::connecting(ui, view)
                    };
                });
                y = shown.bottom() + 8.;
            }
            if let Some(refused) = &view.card {
                let shown = note(ui, "room_decision", bounds(y), VIOLET, |ui| {
                    command = decision(ui, view, refused).or(command.take());
                });
                y = shown.bottom() + 8.;
            }
            if !beside {
                top = y;
            }
        }
        if model.playing && model.home.score.is_some_and(|s| s.goal > 0 && !s.won) {
            // Below the score.
            top += 42.;
        }
        if view.role.is_some() && bottom - top >= 30. {
            command = command.or(self.people_card(ui, pos2(left, top), bottom, model));
        }
        if command.is_some() {
            self.room.command = command;
        }
    }

    /// The connection is gone for longer than a moment.
    fn late(&mut self, ui: &Ui, view: &View) -> bool {
        if view.status == Status::Live {
            self.room.lost = None;
            return false;
        }
        let now = ui.input(|i| i.time);
        let since = now - *self.room.lost.get_or_insert(now);
        if since < PATIENCE && view.role.is_some() {
            let rest = Duration::from_secs_f64((PATIENCE - since).max(0.02));
            ui.ctx().request_repaint_after(rest);
            return false;
        }
        true
    }

    /// Who is here and what they do.
    fn people_card(
        &mut self,
        ui: &mut Ui,
        corner: egui::Pos2,
        bottom: f32,
        model: &PanelModel<'_>,
    ) -> Option<Command> {
        let view = &model.home.room;
        let space = bottom - corner.y;
        // During Play the game has the screen, and a low window has no space for the names.
        let small = model.playing || space < 90.;
        let open = !small && !self.room.folded;
        let mut command = None;
        let mut invite = false;
        let folded = &mut self.room.folded;
        let bounds = Rect::from_min_size(corner, vec2(PEOPLE, space.max(1.)));
        card(ui, "room_people", bounds, theme().field, |ui| {
            let r = row(ui, 18.);
            let count = view.online().count();
            let title = format!("{}  ·  {count}", tr("In the room", "Odadakiler"));
            if !small {
                let hit = click(ui, r.expand2(vec2(4., 3.)), "fold");
                hit.widget_info(|| {
                    WidgetInfo::selected(WidgetType::CollapsingHeader, true, open, &title)
                });
                if hit.hovered() || hit.has_focus() {
                    ui.painter().rect_filled(r.expand2(vec2(4., 3.)), 5, HOVER);
                }
                if hit.clicked() {
                    *folded = !*folded;
                }
            }
            let p = ui.painter();
            let mut start = r.left_center();
            if small {
                dot(p, start + vec2(6., 0.), view.status);
            } else {
                let symbol = if open { Icon::Down } else { Icon::Right };
                icon(p, start + vec2(6., 0.), 11., symbol, theme().mid);
            }
            start.x += 19.;
            label(p, start, &title, 13., theme().text);
            if !open {
                let others = view.online().filter(|p| !p.me);
                for (i, member) in others.take(6).enumerate() {
                    let at = r.right_center() - vec2(6. + 14. * i as f32, 0.);
                    p.circle_filled(at, 5., member.color);
                }
                return;
            }
            let roomy = space > 130.;
            let alone = roomy && count < 2 && view.role == Some(Role::Owner);
            let files = [view.downloads, view.uploads].iter().flatten().count();
            // The frame, the title and everything below the list.
            let mut rest = 50.;
            if roomy {
                rest += 29. * files as f32;
            }
            if alone {
                rest += 54.;
            }
            ScrollArea::vertical()
                .id_salt("room_people_list")
                .max_height((space - rest).max(30.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    for member in view.online() {
                        ui.push_id(member.id, |ui| {
                            command = person(ui, view, member).or(command.take());
                        });
                    }
                });
            if alone {
                let text = tr("Nobody else is here yet.", "Henüz başka kimse yok.");
                ui.label(RichText::new(text).size(12.).color(theme().mid));
                invite = ui
                    .button(tr("Invite someone…", "Birini davet et…"))
                    .clicked();
            }
            if roomy {
                transfers(ui, view);
            }
        });
        if invite {
            self.room.form.open(Page::Invite);
            self.dialog = Some(Dialog::Room);
        }
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_act_as_placeholders() {
        let text = put("{who}, {item} öğesini sildi", "{item}", "{who} 1");
        assert_eq!(text, "{item}, {who} 1 öğesini sildi");
        assert_eq!(put("plain {x}", "a", "b"), "plain {x}");
    }

    /// Every stored field needs a readable name, also one that a later phase adds.
    #[test]
    fn every_field_that_can_collide_has_a_name() -> Result<(), serde_json::Error> {
        use rengine_core::{Components, EntityUid, Kind, Lighting, Resource};
        let mut keys: Vec<String> = vec![];
        let mut add = |prefix: &str, value: serde_json::Value| {
            let fields = value.as_object().into_iter().flatten();
            keys.extend(fields.map(|(key, _)| format!("{prefix}{key}")));
        };
        add("components.", serde_json::to_value(Components::default())?);
        add("", serde_json::to_value(Lighting::default())?);
        add(
            "",
            serde_json::to_value(Resource {
                source: EntityUid::generate(),
                digest: [0; 32],
                name: String::new(),
                kind: Kind::Model,
                scale: 1.,
                z_up: false,
                preserve_tint: false,
                looped: false,
                gain_db: 0,
            })?,
        );
        assert!(keys.len() > 20);
        for key in keys {
            assert_ne!(field(&key), "settings", "{key}");
        }
        Ok(())
    }
}
