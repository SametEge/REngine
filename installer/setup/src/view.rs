//! The pages of the Setup window. They look like the project center of the editor.

use std::mem::{Discriminant, discriminant};

use egui::{
    Align, Align2, Button, CentralPanel, Checkbox, Color32, ColorImage, Context, Event, FontData,
    FontDefinitions, FontFamily, FontId, Frame, Id, Key, Label, Layout, Margin, ProgressBar,
    RawInput, Rect, Response, RichText, ScrollArea, SidePanel, Stroke, StrokeKind, TextStyle,
    TextureHandle, TextureOptions, TopBottomPanel, Ui, Vec2, Visuals, pos2, vec2,
};

use crate::{
    error::SetupError,
    places::Installed,
    progress::Step,
    session::{Action, Kind, Page, Session},
    text::{Language, size},
};

/// Size of the window in points. Windows scales it for every screen.
pub const SIZE: Vec2 = vec2(720., 450.);

/// A new page takes no answer for this many seconds. Nobody has read it by then, so the click
/// belongs to the page before.
const PAUSE: f64 = 0.5;
const RAIL: f32 = 208.;
/// Room for the line around a focused button. Everything on a page ends at the same place.
const AROUND: i8 = 5;
const BACKGROUND: Color32 = Color32::from_rgb(15, 19, 27);
const SURFACE: Color32 = Color32::from_rgb(25, 31, 43);
const EDGE: Color32 = Color32::from_rgb(51, 61, 79);
const FIELD: Color32 = Color32::from_rgb(92, 110, 142);
const CYAN: Color32 = Color32::from_rgb(99, 229, 255);
const PRIMARY: Color32 = Color32::from_rgb(145, 239, 255);
const INK: Color32 = Color32::from_rgb(7, 27, 38);
const TEXT: Color32 = Color32::from_rgb(236, 242, 255);
const MID: Color32 = Color32::from_rgb(180, 193, 220);
const DIM: Color32 = Color32::from_rgb(141, 159, 192);
const RED: Color32 = Color32::from_rgb(255, 132, 150);
const RED_INK: Color32 = Color32::from_rgb(48, 8, 18);

/// How much a button wants to be clicked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Weight {
    /// The one suggested way on.
    Primary,
    /// Every other way.
    Plain,
    /// The way that deletes personal data.
    Danger,
}

/// Fonts, the logo and the memory of the last page.
pub struct View {
    logo: TextureHandle,
    shown: Option<Discriminant<Page>>,
    /// When the present page appeared.
    since: f64,
    language: Option<Language>,
}

fn medium() -> FontFamily {
    FontFamily::Name("Ubuntu Medium".into())
}

/// Fonts and colours of the editor.
fn dress(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    for (name, data) in [
        ("Ubuntu Light", epaint_default_fonts::UBUNTU_LIGHT),
        (
            "Ubuntu Medium",
            include_bytes!("../../../crates/rengine_ui/assets/Ubuntu-Medium.ttf"),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(data).into());
    }
    for (family, name) in [
        (FontFamily::Proportional, "Ubuntu Light"),
        (FontFamily::Monospace, "Ubuntu Light"),
        (medium(), "Ubuntu Medium"),
    ] {
        fonts.families.insert(family, vec![name.into()]);
    }
    ctx.set_fonts(fonts);
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BACKGROUND;
    visuals.extreme_bg_color = SURFACE;
    visuals.error_fg_color = RED;
    visuals.hyperlink_color = CYAN;
    visuals.selection.bg_fill = CYAN;
    visuals.selection.stroke = Stroke::new(1_f32, INK);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, TEXT);
    for (style, line, mark) in [
        (&mut visuals.widgets.inactive, FIELD, TEXT),
        (&mut visuals.widgets.hovered, CYAN, TEXT),
        (&mut visuals.widgets.active, CYAN, CYAN),
        (&mut visuals.widgets.open, CYAN, CYAN),
    ] {
        style.bg_fill = SURFACE;
        style.weak_bg_fill = SURFACE;
        style.bg_stroke = Stroke::new(1_f32, line);
        style.fg_stroke = Stroke::new(1.5_f32, mark);
        style.corner_radius = 5.into();
        style.expansion = 0.;
    }
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(25., medium())),
            (TextStyle::Body, FontId::proportional(15.)),
            (TextStyle::Button, FontId::proportional(15.)),
            (TextStyle::Monospace, FontId::monospace(15.)),
            (TextStyle::Small, FontId::proportional(13.)),
        ]
        .into();
        style.spacing.item_spacing = vec2(10., 8.);
        style.spacing.icon_width = 20.;
        style.spacing.icon_width_inner = 12.;
        style.spacing.icon_spacing = 10.;
        style.spacing.interact_size.y = 28.;
        style.interaction.selectable_labels = false;
    });
    // The window has one size, so a zoom would only cut it off.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
}

/// The logo of the editor. A picture that cannot be read leaves an empty place.
fn logo(ctx: &Context) -> TextureHandle {
    let bytes = include_bytes!("../assets/kanat-256.png");
    let picture = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map(|picture| {
            // Half the size keeps the edges smooth on a usual screen.
            let picture = picture.into_rgba8();
            let small = image::imageops::thumbnail(&picture, 192, 192);
            ColorImage::from_rgba_unmultiplied([192, 192], &small)
        })
        .unwrap_or_default();
    ctx.load_texture("logo", picture, TextureOptions::LINEAR)
}

/// A button of the same height everywhere.
fn button(ui: &mut Ui, text: &str, weight: Weight) -> Response {
    let (fill, ink, line) = match weight {
        Weight::Primary => (PRIMARY, INK, PRIMARY),
        Weight::Danger => (RED, RED_INK, RED),
        Weight::Plain => (SURFACE, TEXT, FIELD),
    };
    let text = RichText::new(text).family(medium()).size(15.).color(ink);
    let button = Button::new(text)
        .fill(fill)
        .stroke(Stroke::new(1_f32, line))
        .corner_radius(7.)
        .min_size(vec2(96., 36.));
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = vec2(18., 8.);
            ui.add(button)
        })
        .inner;
    ring(ui, &response, 9);
    if response.hovered() && weight != Weight::Plain {
        let light = Color32::from_white_alpha(38);
        ui.painter().rect_filled(response.rect, 7, light);
    }
    response
}

/// Show where the keyboard is.
fn ring(ui: &Ui, response: &Response, radius: u8) {
    if response.has_focus() {
        let rect = response.rect.expand(3.);
        ui.painter()
            .rect_stroke(rect, radius, (1.5, CYAN), StrokeKind::Outside);
    }
}

/// A check box whose whole line can be clicked.
fn choice(ui: &mut Ui, on: &mut bool, text: &str) {
    let response = ui.add(Checkbox::new(on, RichText::new(text).color(TEXT)));
    ring(ui, &response, 5);
}

fn paragraph(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).color(MID));
}

fn small(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.label(RichText::new(text).small().color(color));
}

/// A path in one line. The full one appears under the mouse when it is too long.
fn path(ui: &mut Ui, path: &std::path::Path) {
    let text = path.display().to_string();
    // Without the margins and the line of the frame.
    let width = ui.available_width() - 26.;
    Frame::NONE
        .fill(SURFACE)
        .stroke(Stroke::new(1_f32, EDGE))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.add(Label::new(RichText::new(&text).color(TEXT)).truncate())
                .on_hover_text(&text);
        });
}

impl View {
    /// Prepare fonts, colours and the logo.
    pub fn new(ctx: &Context) -> Self {
        dress(ctx);
        Self {
            logo: logo(ctx),
            shown: None,
            since: 0.,
            language: None,
        }
    }

    /// Forget the second half of a double click and a held key. The main buttons of all pages lie
    /// at the same place, so they would answer a question that nobody has seen yet.
    pub fn listen(&self, ctx: &Context, session: &Session, input: &mut RawInput) {
        let new = self.shown != Some(discriminant(&session.page));
        let early = new || input.time.is_some_and(|now| now < self.since + PAUSE);
        input.events.retain(|event| match event {
            Event::PointerButton { pressed, .. } => !(early && *pressed),
            Event::Key {
                key: key @ (Key::Enter | Key::Space | Key::Escape),
                pressed,
                ..
            } => !(*pressed && (early || ctx.input(|i| i.key_down(*key)))),
            _ => true,
        });
    }

    /// Draw the present page. The answer is a click that the window has to follow.
    pub fn show(&mut self, ctx: &Context, session: &mut Session) -> Option<Action> {
        let page = discriminant(&session.page);
        let fresh = self.shown.replace(page) != Some(page);
        if fresh {
            self.since = ctx.input(|i| i.time);
        }
        let translated = self.language.replace(session.language) != Some(session.language);
        if translated {
            // The words have other widths now.
            ctx.request_discard("language");
        }
        self.rail(ctx, session);
        let mut action = None;
        CentralPanel::default()
            .frame(Frame::NONE.fill(BACKGROUND).inner_margin(Margin {
                left: 34,
                right: 30,
                top: 34,
                bottom: 24,
            }))
            .show(ctx, |ui| action = body(ui, session, fresh));
        if action.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = session.back();
        }
        action
    }

    fn rail(&self, ctx: &Context, session: &mut Session) {
        let frame = Frame::NONE.fill(SURFACE).inner_margin(Margin {
            left: 26,
            right: 14,
            top: 30,
            bottom: 20,
        });
        SidePanel::left("rail")
            .exact_width(RAIL)
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ctx, |ui| {
                let picture = ui.allocate_space(vec2(96., 96.)).1.translate(vec2(-6., 0.));
                let whole = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
                ui.painter()
                    .image(self.logo.id(), picture, whole, Color32::WHITE);
                ui.add_space(10.);
                ui.heading(RichText::new("REngine").color(TEXT));
                if let Some(version) = session.offered() {
                    small(ui, version.to_string(), DIM);
                }
                if session.name() != "REngine" {
                    small(ui, session.name(), DIM);
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| language(ui, session));
                });
                let edge = ui.clip_rect().right_top();
                let line = ui.clip_rect().y_range();
                ui.painter().vline(edge.x - 0.5, line, (1., EDGE));
            });
    }
}

/// Both languages side by side, so that everybody can read the own one.
fn language(ui: &mut Ui, session: &mut Session) {
    for (language, name) in [
        (Language::Turkish, "Türkçe"),
        (Language::English, "English"),
    ] {
        let active = session.language == language;
        let color = if active { CYAN } else { DIM };
        let text = RichText::new(name).small().color(color);
        let response = ui.add(Button::new(text).frame(false).selected(false));
        response.widget_info(|| {
            let kind = egui::WidgetType::SelectableLabel;
            egui::WidgetInfo::selected(kind, true, active, name)
        });
        if active {
            // The line says the same as the colour.
            let y = response.rect.bottom() + 1.;
            ui.painter().hline(response.rect.x_range(), y, (1.5, CYAN));
        }
        ring(ui, &response, 5);
        if response.clicked() {
            session.language = language;
        }
    }
}

/// The buttons of a page from right to left. The first one gets the keyboard.
fn buttons<A: Copy>(ui: &mut Ui, fresh: bool, list: &[(&str, Weight, A)]) -> Option<A> {
    let mut clicked = None;
    TopBottomPanel::bottom(Id::new("buttons"))
        .frame(Frame::NONE.inner_margin(Margin::same(AROUND)))
        .show_separator_line(false)
        .show_inside(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (n, (text, weight, answer)) in list.iter().enumerate() {
                    let response = button(ui, text, *weight);
                    if fresh && n == 0 {
                        response.request_focus();
                    }
                    if response.clicked() {
                        clicked = Some(*answer);
                    }
                }
            });
        });
    clicked
}

/// Content above the buttons.
fn content(ui: &mut Ui, title: &str, show: impl FnOnce(&mut Ui)) {
    let margin = Margin {
        right: AROUND,
        ..Margin::ZERO
    };
    CentralPanel::default()
        .frame(Frame::NONE.inner_margin(margin))
        .show_inside(ui, |ui| {
            ui.heading(RichText::new(title).color(TEXT));
            ui.add_space(4.);
            show(ui);
        });
}

fn body(ui: &mut Ui, session: &mut Session, fresh: bool) -> Option<Action> {
    let language = session.language;
    let t = |english, turkish| language.pick(english, turkish);
    match &session.page {
        Page::Install => install_page(ui, session, fresh),
        Page::Update => {
            let answers = [
                (t("Update", "Güncelle"), Weight::Primary, true),
                (t("Cancel", "İptal"), Weight::Plain, false),
            ];
            let answer = buttons(ui, fresh, &answers);
            content(ui, t("Update REngine", "REngine'i güncelle"), |ui| {
                let old = session.installed.as_ref().and_then(|i| i.version.as_ref());
                if let (Some(old), Some(new)) = (old, session.offered()) {
                    versions(ui, &old.to_string(), &new.to_string());
                }
                paragraph(
                    ui,
                    t(
                        "Your projects, settings and accounts stay as they are.",
                        "Projeleriniz, ayarlarınız ve hesaplarınız olduğu gibi kalır.",
                    ),
                );
                ui.add_space(8.);
                place(ui, session.installed.as_ref(), language);
            });
            match answer? {
                true => session.install(Kind::Update),
                false => return Some(Action::Close),
            }
            None
        }
        Page::Maintain => maintain_page(ui, session, fresh),
        Page::Remove => remove_page(ui, session, fresh),
        Page::Confirm => confirm_page(ui, session, fresh),
        Page::Working(kind) => {
            let kind = *kind;
            working_page(ui, session, kind, fresh);
            None
        }
        Page::Done(kind, notes) => {
            let open = *kind != Kind::Remove && session.editor().is_some();
            let close = (t("Close", "Kapat"), Weight::Plain, Action::Close);
            let answers = if open {
                let open = t("Open REngine", "REngine'i aç");
                vec![(open, Weight::Primary, Action::Open), close]
            } else {
                vec![(close.0, Weight::Primary, Action::Close)]
            };
            let answer = buttons(ui, fresh, &answers);
            let title = match kind {
                Kind::Remove => t("REngine is removed", "REngine kaldırıldı"),
                _ => t("REngine is ready", "REngine hazır"),
            };
            let text = match kind {
                Kind::Remove if session.settings || session.projects => t(
                    "The program and everything you chose are gone from this computer.",
                    "Program ve seçtikleriniz bu bilgisayardan silindi.",
                ),
                Kind::Remove => t(
                    "Your projects and settings are still here. A later installation finds them \
                     again.",
                    "Projeleriniz ve ayarlarınız duruyor. Yeniden kurarsanız kaldığınız yerden devam \
                     edersiniz.",
                ),
                _ => t(
                    "You find it in the Start menu.",
                    "Başlat menüsünde bulabilirsiniz.",
                ),
            };
            content(ui, title, |ui| {
                paragraph(ui, text);
                ui.add_space(6.);
                // The names of many projects need more room than the page has.
                ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for note in notes {
                            group(ui, |ui| paragraph(ui, note.text(language)));
                        }
                    });
            });
            answer
        }
        Page::Problem(_) => problem_page(ui, session, fresh),
    }
}

/// Old and new version as the main message of the page.
fn versions(ui: &mut Ui, old: &str, new: &str) {
    ui.horizontal(|ui| {
        let big = |text: &str, color| RichText::new(text).size(20.).family(medium()).color(color);
        ui.label(big(old, DIM));
        let (_, rect) = ui.allocate_space(vec2(26., 20.));
        let (from, to) = (rect.left_center(), rect.right_center());
        let line = Stroke::new(1.5_f32, DIM);
        ui.painter().line_segment([from, to], line);
        for y in [-4., 4.] {
            ui.painter().line_segment([to, to + vec2(-5., y)], line);
        }
        ui.label(big(new, CYAN));
    });
    ui.add_space(4.);
}

/// A frame around one note.
fn group(ui: &mut Ui, show: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(SURFACE)
        .corner_radius(7)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            show(ui);
        });
}

/// The folder of an installed program.
fn place(ui: &mut Ui, installed: Option<&Installed>, language: Language) {
    if let Some(installed) = installed {
        small(ui, language.pick("Folder", "Klasör"), DIM);
        path(ui, &installed.folder);
    }
}

fn install_page(ui: &mut Ui, session: &mut Session, fresh: bool) -> Option<Action> {
    let language = session.language;
    let t = |english, turkish| language.pick(english, turkish);
    let answers = [
        (t("Install", "Kur"), Weight::Primary, true),
        (t("Cancel", "İptal"), Weight::Plain, false),
    ];
    let answer = buttons(ui, fresh, &answers);
    let mut action = None;
    content(ui, t("Install REngine", "REngine'i kur"), |ui| {
        paragraph(
            ui,
            t(
                "For your Windows account only, so no administrator is needed.",
                "Yalnızca sizin Windows hesabınıza kurulur, yönetici izni gerekmez.",
            ),
        );
        ui.add_space(8.);
        small(ui, t("Folder", "Klasör"), DIM);
        ui.horizontal(|ui| {
            let change = t("Change…", "Değiştir…");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, change, Weight::Plain).clicked() {
                    action = Some(Action::Browse);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    path(ui, &session.folder);
                });
            });
        });
        match &session.folder_problem {
            Some(problem) => small(ui, problem.message(language), RED),
            None => {
                let needed = size(session.size());
                let text = match language {
                    Language::English => format!("Needs {needed}"),
                    Language::Turkish => format!("{needed} yer gerekir"),
                };
                small(ui, text, DIM);
            }
        }
        ui.add_space(6.);
        choice(
            ui,
            &mut session.desktop,
            t("Add a shortcut to the desktop", "Masaüstüne kısayol ekle"),
        );
        choice(
            ui,
            &mut session.folder_menu,
            t(
                "Add “Open with REngine” to the right-click menu of folders",
                "Klasörlerin sağ tık menüsüne “REngine ile aç” ekle",
            ),
        );
        ui.add_space(6.);
        small(
            ui,
            t(
                "This version has no digital signature yet, so Windows cannot name its publisher.",
                "Bu sürümün henüz dijital imzası yok, bu yüzden Windows yayımcısını tanıyamaz.",
            ),
            DIM,
        );
    });
    match answer {
        Some(true) => session.install(Kind::Install),
        Some(false) => return Some(Action::Close),
        None => return action,
    }
    None
}

/// A wide button with an explanation.
fn row(ui: &mut Ui, title: &str, text: &str) -> bool {
    let size = vec2(ui.available_width(), 62.);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{title}. {text}"))
    });
    let line = if response.hovered() { CYAN } else { EDGE };
    let painter = ui.painter();
    painter.rect(rect, 8, SURFACE, (1., line), StrokeKind::Inside);
    let left = rect.left() + 16.;
    painter.text(
        pos2(left, rect.top() + 21.),
        Align2::LEFT_CENTER,
        title,
        FontId::new(15., medium()),
        TEXT,
    );
    painter.text(
        pos2(left, rect.bottom() - 19.),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(13.),
        MID,
    );
    ring(ui, &response, 10);
    response.clicked()
}

fn maintain_page(ui: &mut Ui, session: &mut Session, fresh: bool) -> Option<Action> {
    let language = session.language;
    let t = |english, turkish| language.pick(english, turkish);
    let version = session.installed.as_ref().and_then(|i| i.version.clone());
    let can_repair = session.offered().is_some();
    let close = (t("Close", "Kapat"), Weight::Plain, Action::Close);
    let answers = if version.is_some() {
        let open = t("Open REngine", "REngine'i aç");
        vec![(open, Weight::Primary, Action::Open), close]
    } else {
        vec![close]
    };
    let answer = buttons(ui, fresh, &answers);
    let title = match (&version, language) {
        (Some(version), Language::English) => format!("REngine {version} is installed"),
        (Some(version), Language::Turkish) => format!("REngine {version} kurulu"),
        (None, _) => t("REngine is damaged", "REngine'in dosyaları bozuk").to_owned(),
    };
    let (mut repair, mut remove) = (false, false);
    content(ui, &title, |ui| {
        place(ui, session.installed.as_ref(), language);
        ui.add_space(10.);
        if can_repair {
            repair = row(
                ui,
                t("Repair", "Onar"),
                t(
                    "Brings back missing or damaged program files.",
                    "Eksik ya da bozulmuş program dosyalarını yeniler.",
                ),
            );
        }
        remove = row(
            ui,
            t("Remove…", "Kaldır…"),
            t(
                "Deletes the program. Your projects and settings can stay.",
                "Programı siler. Projeleriniz ve ayarlarınız kalabilir.",
            ),
        );
    });
    if repair {
        session.install(Kind::Repair);
    } else if remove {
        session.removal();
    }
    answer
}

fn remove_page(ui: &mut Ui, session: &mut Session, fresh: bool) -> Option<Action> {
    let language = session.language;
    let t = |english, turkish| language.pick(english, turkish);
    let answers = [
        (t("Remove", "Kaldır"), Weight::Primary, true),
        (t("Cancel", "İptal"), Weight::Plain, false),
    ];
    let answer = buttons(ui, fresh, &answers);
    content(ui, t("Remove REngine", "REngine'i kaldır"), |ui| {
        paragraph(
            ui,
            t(
                "The program and its shortcuts are deleted. Your projects and settings stay on \
                 this computer.",
                "Program ve kısayolları silinir. Projeleriniz ve ayarlarınız bu bilgisayarda kalır.",
            ),
        );
        let count = session.listed.len();
        if count == 0 && !session.has_settings {
            return;
        }
        ui.add_space(12.);
        small(
            ui,
            t(
                "Only if you also want to delete them:",
                "Yalnızca bunları da silmek isterseniz:",
            ),
            DIM,
        );
        if session.has_settings {
            choice(
                ui,
                &mut session.settings,
                t(
                    "Settings, chats and saved AI accounts",
                    "Ayarlar, sohbetler ve kayıtlı YZ hesapları",
                ),
            );
        }
        if count > 0 {
            let text = match language {
                Language::English if count == 1 => "1 project in the REngine folder".into(),
                Language::English => format!("{count} projects in the REngine folder"),
                Language::Turkish => format!("REngine klasöründeki {count} proje"),
            };
            choice(ui, &mut session.projects, &text);
            ui.add_space(2.);
            small(ui, session.projects_folder().display().to_string(), DIM);
            small(
                ui,
                t(
                    "Projects in other folders are never touched.",
                    "Başka klasörlerdeki projelere hiç dokunulmaz.",
                ),
                DIM,
            );
        }
    });
    match answer? {
        true => session.remove(false),
        false => return session.back(),
    }
    None
}

fn confirm_page(ui: &mut Ui, session: &mut Session, fresh: bool) -> Option<Action> {
    let language = session.language;
    let t = |english, turkish| language.pick(english, turkish);
    // The way back has the keyboard, and it lies where the button of the page before was.
    let answers = [
        (t("Back", "Geri"), Weight::Plain, false),
        (
            t("Delete for good and remove", "Kalıcı olarak sil ve kaldır"),
            Weight::Danger,
            true,
        ),
    ];
    let answer = buttons(ui, fresh, &answers);
    let title = t(
        "Delete these for good?",
        "Bunlar kalıcı olarak silinsin mi?",
    );
    content(ui, title, |ui| {
        paragraph(
            ui,
            t(
                "They do not go to the Recycle Bin. This cannot be undone.",
                "Geri Dönüşüm Kutusu'na gitmezler. Bu işlem geri alınamaz.",
            ),
        );
        ui.add_space(8.);
        let left = ui.available_height() - 24.;
        group(ui, |ui| {
            ScrollArea::vertical()
                .max_height(left)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if session.settings {
                        ui.label(t(
                            "Settings, chats and saved AI accounts",
                            "Ayarlar, sohbetler ve kayıtlı YZ hesapları",
                        ));
                    }
                    if session.projects {
                        for project in &session.listed {
                            let name = project.file_name().unwrap_or_default();
                            let name = name.to_string_lossy();
                            ui.label(match language {
                                Language::English => format!("Project “{name}”"),
                                Language::Turkish => format!("“{name}” projesi"),
                            });
                        }
                    }
                });
        });
    });
    match answer? {
        true => session.remove(true),
        false => return session.back(),
    }
    None
}

/// Finished part of the whole work. The steps take about as long as their share.
fn part(kind: Kind, step: Step, part: f32) -> f32 {
    let (start, share) = match (kind, step) {
        (_, Step::Preparing) => (0., 0.02),
        (_, Step::Unpacking) => (0.02, 0.58),
        (_, Step::Checking) => (0.6, 0.2),
        (Kind::Remove, Step::Deleting) => (0.02, 0.38),
        (Kind::Remove, Step::Files) => (0.4, 0.4),
        (_, Step::Files | Step::Deleting) => (0.8, 0.08),
        (_, Step::Registering) => (0.88, 0.06),
        (_, Step::Cleaning) => (0.94, 0.06),
    };
    start + share * part.clamp(0., 1.)
}

fn working_page(ui: &mut Ui, session: &mut Session, kind: Kind, fresh: bool) {
    let language = session.language;
    let t = |english, turkish| language.pick(english, turkish);
    let Some(progress) = session.progress() else {
        return;
    };
    let (step, done) = progress.now();
    let stop = (t("Stop", "Durdur"), Weight::Plain, ());
    // After the exchange has begun, only the end or a complete way back keeps the program whole.
    let list = if progress.can_stop() {
        &[stop][..]
    } else {
        &[]
    };
    if buttons(ui, fresh, list).is_some() {
        progress.stop();
    }
    let title = match kind {
        Kind::Install => t("Installing REngine", "REngine kuruluyor"),
        Kind::Update => t("Updating REngine", "REngine güncelleniyor"),
        Kind::Repair => t("Repairing REngine", "REngine onarılıyor"),
        Kind::Remove => t("Removing REngine", "REngine kaldırılıyor"),
    };
    let text = match step {
        _ if progress.stopping() => t("Stopping…", "Durduruluyor…"),
        Step::Preparing => t("Getting ready", "Hazırlanıyor"),
        Step::Unpacking => t("Copying the new files", "Yeni dosyalar kopyalanıyor"),
        Step::Checking => t("Trying the graphics card", "Ekran kartı deneniyor"),
        Step::Files if kind == Kind::Remove => t("Deleting the program", "Program siliniyor"),
        Step::Files => t("Putting the files in place", "Dosyalar yerine konuyor"),
        Step::Registering if kind == Kind::Remove => {
            t("Removing the shortcuts", "Kısayollar siliniyor")
        }
        Step::Registering => t("Creating the shortcuts", "Kısayollar oluşturuluyor"),
        Step::Cleaning => t("Cleaning up", "Temizleniyor"),
        Step::Deleting => t("Deleting what you chose", "Seçtikleriniz siliniyor"),
    };
    let whole = part(kind, step, done);
    content(ui, title, |ui| {
        paragraph(ui, text);
        ui.add_space(12.);
        ui.add(
            ProgressBar::new(whole)
                .desired_height(10.)
                .desired_width(ui.available_width())
                .corner_radius(5)
                .fill(CYAN)
                // Nobody knows how long a driver takes to answer.
                .animate(step == Step::Checking),
        );
        let percent = ((whole * 100.) as u32).to_string();
        small(ui, t("{}%", "%{}").replace("{}", &percent), DIM);
    });
}

fn problem_page(ui: &mut Ui, session: &mut Session, fresh: bool) -> Option<Action> {
    #[derive(Clone, Copy)]
    enum Answer {
        Again,
        Insist,
        Close,
    }
    let language = session.language;
    let t = |english, turkish| language.pick(english, turkish);
    let Page::Problem(error) = &session.page else {
        return None;
    };
    let close = (t("Close", "Kapat"), Weight::Plain, Answer::Close);
    let again = (
        t("Try again", "Yeniden dene"),
        Weight::Primary,
        Answer::Again,
    );
    let answers = match error {
        SetupError::Graphics => {
            let insist = t("Install anyway", "Yine de kur");
            vec![again, (insist, Weight::Plain, Answer::Insist), close]
        }
        // Trying these again cannot change anything.
        SetupError::Newer(_)
        | SetupError::Empty
        | SetupError::Damaged(_)
        | SetupError::Missing
        | SetupError::Start(..)
        | SetupError::Old(_) => vec![(close.0, Weight::Primary, Answer::Close)],
        _ if session.can_retry() => vec![again, close],
        _ => vec![(close.0, Weight::Primary, Answer::Close)],
    };
    let answer = buttons(ui, fresh, &answers);
    content(ui, error.title(language), |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .show(ui, |ui| paragraph(ui, error.message(language)));
    });
    match answer? {
        Answer::Again => session.retry(false),
        Answer::Insist => session.retry(true),
        Answer::Close => return Some(Action::Close),
    }
    None
}

#[cfg(test)]
mod tests;
