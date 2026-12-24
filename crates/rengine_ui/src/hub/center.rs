//! Native project launcher. File operations still go through the runtime's project commands.
use super::*;
mod guide;
use egui::{
    Align, Align2, FontFamily, FontId, Margin, Rect, StrokeKind, TextEdit, TextStyle,
    TextureHandle, UiBuilder, WidgetInfo, WidgetType,
    epaint::text::{FontData, FontInsert, FontPriority, InsertFontFamily},
    pos2,
};

const BACKGROUND: Color32 = Color32::from_rgb(15, 19, 27);
const SURFACE: Color32 = Color32::from_rgb(25, 31, 43);
const EDGE: Color32 = Color32::from_rgb(51, 61, 79);
const SELECTED: Color32 = Color32::from_rgb(24, 57, 74);
const INK: Color32 = Color32::from_rgb(7, 27, 38);

fn surface() -> Color32 {
    if crate::locale::high_contrast() {
        theme().panel
    } else {
        SURFACE
    }
}

fn edge() -> Color32 {
    if crate::locale::high_contrast() {
        theme().border
    } else {
        EDGE
    }
}

pub(crate) fn typography(ui: &mut Ui) {
    let family = FontFamily::Name("Ubuntu Medium".into());
    if ui.fonts(|f| f.definitions().families.contains_key(&family)) {
        ui.style_mut()
            .text_styles
            .insert(TextStyle::Heading, FontId::new(30., family));
    } else {
        ui.ctx().add_font(FontInsert::new(
            "Ubuntu Medium",
            FontData::from_static(include_bytes!("../../assets/Ubuntu-Medium.ttf")),
            vec![InsertFontFamily {
                family,
                priority: FontPriority::Highest,
            }],
        ));
        ui.ctx().request_discard("Load project center font");
    }
}

fn font(ui: &Ui, size: f32) -> FontId {
    FontId::new(size, TextStyle::Heading.resolve(ui.style()).family)
}

fn heading(ui: &Ui, at: egui::Pos2, text: &str, size: f32) {
    ui.painter()
        .text(at, Align2::LEFT_CENTER, text, font(ui, size), theme().text);
}

fn interactive(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash,
    title: &str,
    selected: bool,
) -> egui::Response {
    let response = click(ui, r, id);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            title,
        )
    });
    if response.has_focus() && ui.input(|i| !i.pointer.any_down()) {
        ui.painter()
            .rect_stroke(r.expand(2.), 8, (1., CYAN), StrokeKind::Outside);
    }
    response
}

impl Panels {
    pub(super) fn project_center(
        &mut self,
        ctx: &egui::Context,
        model: &PanelModel<'_>,
    ) -> PanelOutput {
        let v = model.home;
        let bg = if crate::locale::high_contrast() {
            theme().inset
        } else {
            BACKGROUND
        };
        let viewport = egui::CentralPanel::default()
            .frame(Frame::NONE.fill(bg))
            .show(ctx, |ui| {
                typography(ui);
                ui.spacing_mut().item_spacing.y = 0.;
                ui.visuals_mut().extreme_bg_color = surface();
                ui.visuals_mut().widgets.inactive.bg_stroke.color = theme().field;

                let all = ui.max_rect();
                let compact = all.height() < 700.;
                let sidebar = (all.width() * 0.18).clamp(172., 238.);
                let width = (all.width() - sidebar - if all.width() < 1060. { 48. } else { 96. })
                    .clamp(300., 1080.);
                let x = all.left() + (all.width() + sidebar - width) / 2.;
                let main = Rect::from_min_size(pos2(x, all.top()), vec2(width, all.height()));
                let welcome = v.screen == Screen::Welcome;
                let ready = !model.assistant.busy && model.assistant.review.is_none();
                let state = &mut self.hub;
                let mut page = if welcome {
                    Page::Guide
                } else if let Some(tab) = state.tab {
                    tab
                } else {
                    first_page(v)
                };
                if state.form.count == 0 {
                    state.form.count = 3;
                    state.form.location.folder = v.parent.to_string_lossy().into_owned();
                    state.open.folder = state.form.location.folder.clone();
                }
                // The proposed name follows the language until somebody writes another one.
                let title = tr("My First Game", "İlk Oyunum");
                let form = &mut state.form;
                if form.name == form.proposed && !form.proposed.starts_with(title) {
                    form.proposed = (1..)
                        .map(|i| format!("{title} {i}"))
                        .find(|s| !v.recent.iter().any(|p| p.name == *s))
                        .unwrap_or_default();
                    form.name.clone_from(&form.proposed);
                }
                if let Some(target) = navigation(
                    ui,
                    all.split_left_right_at_x(all.left() + sidebar).0,
                    self.logo.as_ref(),
                    page,
                    v.recent.len(),
                    !welcome || ready,
                ) {
                    if matches!(page, Page::Open(Some(_))) {
                        state.open = Location {
                            folder: v.parent.to_string_lossy().into_owned(),
                            ..Default::default()
                        };
                    }
                    page = target;
                }
                let rail = all.split_left_right_at_x(all.left() + sidebar).0;
                if shared_room(ui, rail, v.room.status, !welcome || ready) {
                    // The guide has no place for a project that arrives.
                    if page == Page::Guide {
                        page = Page::Recent;
                    }
                    self.dialog = Some(Dialog::Room);
                }
                if let Some(turkish) = language(ui, all.split_left_right_at_x(all.left() + sidebar).0) {
                    self.ai.request = Some(crate::Request::Language(turkish));
                }
                let shortcuts = page == Page::Recent && v.recent.len() <= 3;
                if !matches!(page, Page::Open(_)) {
                    state.template_art(ctx);
                }
                let title = match page {
                    Page::Guide => tr("Start here", "Başlangıç"),
                    Page::New => tr("New project", "Yeni proje"),
                    Page::Recent => tr("My projects", "Projelerim"),
                    Page::Open(None) => tr("Open project", "Proje aç"),
                    Page::Open(Some(_)) => {
                        tr("Change the project location", "Proje konumunu değiştir")
                    }
                };
                let mut body = ui.new_child(UiBuilder::new().max_rect(main));
                ScrollArea::vertical()
                    .id_salt(("center", title))
                    .auto_shrink([false, false])
                    .show(&mut body, |ui| {
                        ui.set_width(width);
                        ui.add_space(if compact {
                            18.
                        } else {
                            (all.height() * 0.065).min(76.)
                        });
                        if page == Page::Guide {
                            if self.guide(ui, model, compact, ready) {
                                self.hub.form.template = Template::Course;
                                page = Page::New;
                            } else if self.skipped_connections() {
                                page = first_page(v);
                            }
                            ui.add_space(18.);
                            return;
                        }
                        let state = &mut self.hub;
                        if page == Page::Recent {
                            if let Some(target) = recent_header(ui, state.artwork.as_ref(), compact, ready) {
                                page = target;
                                return;
                            }
                        } else {
                            let header = row(ui, 38.);
                            heading(ui, header.left_center(), title, if compact { 26. } else { 31. });
                            if page == Page::New && !compact {
                                ui.add_space(5.);
                                let intro = tr(
                                    "Choose a template, name the project and decide where to keep it.",
                                    "Bir şablon seçin, projenize ad verin ve kaydedileceği klasörü belirleyin.",
                                );
                                ui.label(RichText::new(intro).size(15.).color(theme().mid));
                            }
                        }
                        if let Some(msg) = &v.notice {
                            ui.add_space(8.);
                            ui.colored_label(RED, crate::locale::feedback(msg));
                        }
                        ui.add_space(if compact { 14. } else { 24. });
                        let request = match page {
                            Page::Guide => None,
                            Page::New => {
                                create(ui, &mut state.form, state.artwork.as_ref(), compact)
                            }
                            Page::Recent => {
                                let command =
                                    recent(ui, v, &mut page, &mut state.search, &mut state.open);
                                if shortcuts && state.search.trim().is_empty() {
                                    ui.add_space(if compact { 20. } else { 38. });
                                    let r = row(ui, 26.);
                                    let title = tr("Start from a template", "Şablondan başla");
                                    heading(ui, r.left_center(), title, 19.);
                                    ui.add_space(14.);
                                    if let Some(template) =
                                        templates(ui, None, state.artwork.as_ref(), compact)
                                    {
                                        state.form.template = template;
                                        page = Page::New;
                                    }
                                }
                                command
                            }
                            Page::Open(id) => open(ui, &mut state.open, id, v),
                        };
                        if request.is_some() {
                            self.file_request = request;
                        }
                        ui.add_space(18.);
                    });
                if welcome && page != Page::Guide {
                    self.file_request = Some(Command::Continue);
                }
                self.hub.tab = Some(page);
                ui.response()
            })
            .inner;
        if let Some(dialog) = self.dialog {
            self.modal(ctx, dialog, model)
        }
        PanelOutput {
            viewport,
            overlay: None,
            actions: vec![],
        }
    }
}

fn navigation(
    ui: &Ui,
    rail: Rect,
    logo: Option<&TextureHandle>,
    page: Page,
    count: usize,
    enabled: bool,
) -> Option<Page> {
    let p = ui.painter();
    p.rect_filled(rail, 0, surface());
    p.vline(rail.right(), rail.y_range(), (1., edge()));
    let left = rail.left() + 22.;
    let top = rail.top() + 45.;
    if let Some(logo) = logo {
        p.image(
            logo.id(),
            Rect::from_center_size(pos2(left + 17., top), vec2(38., 38.)),
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    }
    heading(ui, pos2(left + 45., top), "REngine", 22.);
    label(
        p,
        pos2(left + 2., top + 57.),
        tr("Project Center", "Proje Merkezi"),
        14.,
        theme().mid,
    );
    let mut next = None;
    for (i, (target, text, symbol)) in [
        (Page::Guide, tr("Start here", "Başlangıç"), Icon::Home),
        (Page::New, tr("New project", "Yeni proje"), Icon::Plus),
        (Page::Recent, tr("My projects", "Projelerim"), Icon::Layers),
        (
            Page::Open(None),
            tr("Open project", "Proje aç"),
            Icon::Folder,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect::from_min_size(
            pos2(rail.left() + 12., top + 79. + i as f32 * 49.),
            vec2(rail.width() - 24., 43.),
        );
        let active = page == target || matches!((page, target), (Page::Open(_), Page::Open(_)));
        if !enabled && !active {
            icon(p, r.left_center() + vec2(21., 0.), 19., symbol, theme().dim);
            label(p, r.left_center() + vec2(40., 0.), text, 15., theme().dim);
            continue;
        }
        let response = interactive(ui, r, ("nav", i), text, active);
        let color = if active { CYAN } else { theme().text };
        if active || response.hovered() {
            p.rect_filled(r, 7, if active { SELECTED } else { HOVER });
        }
        icon(p, r.left_center() + vec2(21., 0.), 19., symbol, color);
        p.text(
            r.left_center() + vec2(40., 0.),
            Align2::LEFT_CENTER,
            text,
            font(ui, 15.),
            color,
        );
        if target == Page::Recent && count > 0 && rail.width() > 182. {
            p.text(
                r.right_center() - vec2(14., 0.),
                Align2::RIGHT_CENTER,
                count,
                FontId::proportional(13.),
                theme().mid,
            );
        }
        if response.clicked() {
            next = Some(target);
        }
    }
    if rail.height() > 390. {
        let y = rail.bottom() - 34.;
        p.hline(left..=rail.right() - 22., y - 32., (1., edge()));
        icon(
            p,
            pos2(left + 9., y),
            18.,
            Icon::Primitive(rengine_core::Shape::Cube),
            theme().dim,
        );
        let engine = tr("Kanat 3D", "Kanat 3B");
        label(p, pos2(left + 26., y), engine, 13., theme().mid);
        p.text(
            pos2(rail.right() - 21., y),
            Align2::RIGHT_CENTER,
            concat!("v", env!("CARGO_PKG_VERSION")),
            FontId::proportional(12.),
            theme().dim,
        );
    }
    next
}

/// Below the pages: work in the project of someone else. True opens the room dialog.
fn shared_room(ui: &Ui, rail: Rect, status: crate::room::Status, enabled: bool) -> bool {
    let r = Rect::from_min_size(
        pos2(rail.left() + 12., rail.top() + 45. + 79. + 4. * 49.),
        vec2(rail.width() - 24., 43.),
    );
    let waiting = status != crate::room::Status::Alone;
    let text = if waiting {
        tr("Connecting…", "Bağlanıyor…")
    } else {
        tr("Join a room", "Odaya katıl")
    };
    let p = ui.painter();
    let response = enabled.then(|| interactive(ui, r, "nav_room", text, false));
    if response.as_ref().is_some_and(|response| response.hovered()) {
        p.rect_filled(r, 7, HOVER);
    }
    let color = match (enabled, waiting) {
        (false, _) => theme().dim,
        (true, true) => crate::room::AMBER,
        (true, false) => theme().text,
    };
    icon(p, r.left_center() + vec2(21., 0.), 19., Icon::Users, color);
    p.text(
        r.left_center() + vec2(40., 0.),
        Align2::LEFT_CENTER,
        text,
        font(ui, 15.),
        color,
    );
    response.is_some_and(|response| response.clicked())
}

/// Both names are written in their own language, so either reader can find the switch.
fn language(ui: &Ui, rail: Rect) -> Option<bool> {
    if rail.height() <= 390. {
        return None;
    }
    let bar = Rect::from_min_max(
        pos2(rail.left() + 20., rail.bottom() - 110.),
        pos2(rail.right() - 20., rail.bottom() - 82.),
    );
    let p = ui.painter();
    p.rect_stroke(bar, 7, (1., edge()), StrokeKind::Inside);
    let current = tr("English", "Türkçe");
    let mut choice = None;
    for (i, name) in ["Türkçe", "English"].into_iter().enumerate() {
        let cell = Rect::from_min_size(
            bar.min + vec2(i as f32 * bar.width() / 2., 0.),
            vec2(bar.width() / 2., bar.height()),
        )
        .shrink(3.);
        let active = name == current;
        let response = interactive(ui, cell, ("language", i), name, active);
        if active || response.hovered() {
            p.rect_filled(cell, 5, if active { SELECTED } else { HOVER });
        }
        p.text(
            cell.center(),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(13.),
            if active { CYAN } else { theme().mid },
        );
        if response.clicked() && !active {
            choice = Some(i == 0);
        }
    }
    choice
}

pub(super) fn artwork(ctx: &egui::Context) -> Option<TextureHandle> {
    let img = image::load_from_memory_with_format(
        include_bytes!("../../assets/templates.png"),
        image::ImageFormat::Png,
    )
    .ok()?
    .into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(ctx.load_texture(
        "Project templates",
        egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
        egui::TextureOptions::LINEAR,
    ))
}

// Each template occupies a horizontal strip of the atlas. Keep the seams out of the sample.
fn template_image(texture: &TextureHandle, kind: Template, rect: Rect) -> egui::Image<'_> {
    let mid = match kind {
        Template::Empty => 1. / 6.,
        Template::Course => 0.5,
        Template::Pine => 5. / 6.,
    };
    let half = (rect.height() / (3. * rect.width())).min(1. / 6. - 0.002);
    egui::Image::new(texture).uv(Rect::from_min_max(
        pos2(0., mid - half),
        pos2(1., mid + half),
    ))
}

fn illustrated_header(
    ui: &mut Ui,
    art: Option<&TextureHandle>,
    kind: Template,
    height: f32,
) -> Rect {
    let width = ui.available_width();
    let r = row(ui, height);
    let p = ui.painter();
    let dark = if crate::locale::high_contrast() {
        theme().panel
    } else {
        Color32::from_rgb(21, 38, 63)
    };
    p.rect_filled(r, 16, dark);
    if let Some(texture) = art.filter(|_| width > 580.) {
        let split = if kind == Template::Pine { 0.46 } else { 0.36 };
        let picture = Rect::from_min_max(r.min + vec2(width * split, 0.), r.max);
        template_image(texture, kind, picture)
            .corner_radius(egui::CornerRadius {
                ne: 16,
                se: 16,
                nw: 0,
                sw: 0,
            })
            .paint_at(ui, picture);
        let mut fade = egui::Mesh::default();
        for (fraction, color) in [(0., dark), (0.04, dark), (0.28, Color32::TRANSPARENT)] {
            let x = picture.left() + fraction * picture.width();
            fade.colored_vertex(pos2(x, r.top()), color);
            fade.colored_vertex(pos2(x, r.bottom()), color);
        }
        for i in [0, 2] {
            fade.add_triangle(i, i + 1, i + 2);
            fade.add_triangle(i + 1, i + 3, i + 2);
        }
        p.add(fade);
    }
    p.rect_stroke(r, 16, (1., theme().field), StrokeKind::Inside);
    r
}

fn recent_header(
    ui: &mut Ui,
    art: Option<&TextureHandle>,
    compact: bool,
    ready: bool,
) -> Option<Page> {
    let r = illustrated_header(ui, art, Template::Pine, if compact { 116. } else { 158. });
    let origin = r.left_center() + vec2(r.width() * 0.036, 0.);
    heading(
        ui,
        origin - vec2(0., if compact { 24. } else { 31. }),
        tr("My projects", "Projelerim"),
        if compact { 26. } else { 33. },
    );
    let h = if compact { 34. } else { 41. };
    let new = Rect::from_min_size(origin + vec2(0., 5.), vec2(142., h));
    let open = Rect::from_min_size(new.right_top() + vec2(12., 0.), vec2(122., h));
    let (create, load) = (
        tr("New project", "Yeni proje"),
        tr("Open project", "Proje aç"),
    );
    if button(ui, new, create, Icon::Plus, true, ready) {
        Some(Page::New)
    } else if button(ui, open, load, Icon::Folder, false, ready) {
        Some(Page::Open(None))
    } else {
        None
    }
}
fn templates(
    ui: &mut Ui,
    current: Option<Template>,
    texture: Option<&TextureHandle>,
    compact: bool,
) -> Option<Template> {
    let mut choice = None;
    let gap = if compact { 12. } else { 18. };
    let width = (ui.available_width() - 2. * gap) / 3.;
    // Reserve enough room for both inputs and the primary action at the minimum window height.
    let height = (width / 2.).min((ui.ctx().content_rect().height() - 407.).max(120.));
    let cards = row(ui, height + if compact { 58. } else { 74. });
    for (i, (kind, title, desc)) in [
        (
            Template::Empty,
            tr("Empty project", "Boş proje"),
            tr("Build your own scene", "Kendi sahnenizi kurun"),
        ),
        (
            Template::Course,
            tr("Collect and finish", "Topla ve bitir"),
            tr(
                "Collect coins, reach the gate",
                "Altınları toplayın, kapıya ulaşın",
            ),
        ),
        (
            Template::Pine,
            "Pine Ridge",
            tr("Edit a forest camp", "Orman kampını düzenleyin"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect::from_min_size(
            cards.min + vec2(i as f32 * (width + gap), 0.),
            vec2(width, cards.height()),
        );
        let selected = current == Some(kind);
        let response = interactive(ui, r, ("template", i), title, selected);
        if response.clicked() {
            choice = Some(kind);
        }
        let p = ui.painter();
        p.rect_filled(
            r,
            10,
            if selected {
                SELECTED
            } else if response.hovered() {
                HOVER
            } else {
                surface()
            },
        );
        let art = Rect::from_min_size(r.min, vec2(width, height));
        if let Some(texture) = texture {
            template_image(texture, kind, art)
                .corner_radius(egui::CornerRadius {
                    nw: 10,
                    ne: 10,
                    sw: 0,
                    se: 0,
                })
                .paint_at(ui, art);
        }
        let color = if selected {
            CYAN
        } else if response.hovered() {
            theme().mid
        } else {
            edge()
        };
        p.rect_stroke(
            r,
            10,
            (if selected { 2. } else { 1. }, color),
            StrokeKind::Inside,
        );
        if selected {
            let c = r.right_top() + vec2(-23., 23.);
            p.circle_filled(c, 12., CYAN);
            p.circle_stroke(c, 12., (1., INK));
            p.line(
                vec![c + vec2(-5., 0.), c + vec2(-1., 4.), c + vec2(6., -4.)],
                (2.3, INK),
            );
        }
        let at = art.left_bottom()
            + vec2(
                if compact { 13. } else { 17. },
                if compact { 18. } else { 24. },
            );
        heading(ui, at, title, if compact { 16. } else { 18. });
        if width > 163. {
            label(
                p,
                at + vec2(0., if compact { 21. } else { 24. }),
                desc,
                13.,
                theme().mid,
            );
        }
    }
    choice
}

fn create(
    ui: &mut Ui,
    form: &mut Form,
    artwork: Option<&TextureHandle>,
    compact: bool,
) -> Option<Command> {
    if let Some(template) = templates(ui, Some(form.template), artwork, compact) {
        form.template = template;
    }
    ui.add_space(if compact { 19. } else { 34. });
    let section = row(ui, 26.);
    icon(
        ui.painter(),
        section.left_center() + vec2(10., 0.),
        20.,
        Icon::Tune,
        theme().mid,
    );
    heading(
        ui,
        section.left_center() + vec2(29., 0.),
        tr("Project settings", "Proje ayarları"),
        19.,
    );
    ui.add_space(if compact { 9. } else { 17. });

    let h = if compact { 34. } else { 40. };
    let labels = row(ui, 20.);
    ui.add_space(6.);
    let fields = row(ui, h);
    let course = form.template == Template::Course;
    let mut name = fields;
    if course {
        let amount = (fields.width() * 0.29).clamp(150., 256.);
        name.max.x -= amount + 22.;
        let coins = Rect::from_min_max(pos2(fields.right() - amount, fields.top()), fields.max);
        heading(
            ui,
            pos2(coins.left(), labels.center().y),
            tr("Coins at the start", "Başlangıç altını"),
            14.,
        );
        counter(ui, coins, &mut form.count);
    }
    let caption = tr("Project name", "Proje adı");
    heading(ui, labels.left_center(), caption, 14.);
    ui.place(
        name,
        entry(&mut form.name, "new_name", caption, false).char_limit(48),
    );
    ui.add_space(if compact { 12. } else { 18. });
    heading_row(ui, tr("Location", "Konum"));
    location(ui, &mut form.location, h);
    let hint = match form.template {
        _ if form.name.trim().is_empty() => tr(
            "Enter a project name to continue.",
            "Devam etmek için bir proje adı girin.",
        ),
        _ if form.location.folder.trim().is_empty() => tr(
            "Choose a folder for the project.",
            "Projeyi kaydetmek için bir klasör seçin.",
        ),
        Template::Course => tr(
            "Press Play, collect the coins with the arrow keys and reach the green gate.",
            "Oynat’a basın, yön tuşlarıyla altınları toplayın ve yeşil kapıya ulaşın.",
        ),
        Template::Empty => tr(
            "Add your first object in the editor.",
            "Boş sahneye ilk nesnenizi editörden ekleyebilirsiniz.",
        ),
        Template::Pine => tr(
            "Edit the tent, the trees and the campfire in the scene.",
            "Çadırı, ağaçları ve kamp ateşini sahnede düzenleyebilirsiniz.",
        ),
    };
    let valid = !form.name.trim().is_empty() && !form.location.folder.trim().is_empty();
    let create = tr("Create project", "Proje oluştur");
    if footer(ui, compact, hint, create, Icon::Plus, valid) {
        return Some(Command::Create(
            form.name.clone(),
            form.location.folder.trim().into(),
            form.template,
            form.count,
        ));
    }
    None
}

fn heading_row(ui: &mut Ui, text: &str) {
    let r = row(ui, 20.);
    heading(ui, r.left_center(), text, 14.);
    ui.add_space(6.);
}

fn entry<'a>(value: &'a mut String, id: &str, placeholder: &str, with_icon: bool) -> TextEdit<'a> {
    TextEdit::singleline(value)
        .id_salt(id)
        .font(FontId::proportional(15.))
        .hint_text(placeholder.to_owned())
        .vertical_align(Align::Center)
        .margin(Margin {
            left: if with_icon { 38 } else { 13 },
            right: 12,
            top: 4,
            bottom: 4,
        })
}

fn counter(ui: &Ui, r: Rect, count: &mut u8) {
    let p = ui.painter();
    p.rect(r, 6, surface(), (1., theme().field), StrokeKind::Inside);
    for n in 1..=3 {
        let cell = Rect::from_min_size(
            r.min + vec2((n - 1) as f32 * r.width() / 3., 0.),
            vec2(r.width() / 3., r.height()),
        )
        .shrink(3.);
        let response = interactive(ui, cell, ("coins", n), &n.to_string(), *count == n);
        if response.clicked() {
            *count = n;
        }
        let selected = *count == n;
        if selected || response.hovered() {
            p.rect_filled(cell, 4, if selected { SELECTED } else { HOVER });
        }
        if selected {
            p.rect_stroke(cell, 4, (1., CYAN), StrokeKind::Inside);
        }
        p.text(
            cell.center(),
            Align2::CENTER_CENTER,
            n,
            font(ui, 15.),
            if selected { CYAN } else { theme().text },
        );
    }
}

fn button(ui: &Ui, rect: Rect, title: &str, symbol: Icon, primary: bool, enabled: bool) -> bool {
    let response = if enabled {
        Some(click(ui, rect, title))
    } else {
        None
    };
    let hot = response
        .as_ref()
        .is_some_and(|r| r.hovered() || r.has_focus());
    let (bg, fg) = match (enabled, primary, hot) {
        (false, _, _) => (surface(), theme().dim),
        (_, true, true) => (Color32::from_rgb(145, 239, 255), INK),
        (_, true, _) => (CYAN, INK),
        (_, _, true) => (HOVER, CYAN),
        _ => (surface(), theme().text),
    };
    let p = ui.painter();
    p.rect_filled(rect, 7, bg);
    if !primary || hot {
        p.rect_stroke(
            rect,
            7,
            (1., if hot { theme().mid } else { theme().field }),
            StrokeKind::Inside,
        );
    }
    let galley = p.layout_no_wrap(title.into(), font(ui, if primary { 16. } else { 14. }), fg);
    let offset = rect.center() - vec2((galley.size().x + 24.) / 2., 0.);
    icon(p, offset + vec2(8., 0.), 18., symbol, fg);
    p.galley(offset + vec2(24., -galley.size().y / 2.), galley, fg);
    if let Some(response) = response {
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));
        response.clicked()
    } else {
        false
    }
}

fn footer(
    ui: &mut Ui,
    compact: bool,
    hint: &str,
    title: &str,
    symbol: Icon,
    enabled: bool,
) -> bool {
    ui.add_space(if compact { 17. } else { 30. });
    let divider = row(ui, 1.);
    line(ui.painter(), divider, divider.top());
    ui.add_space(if compact { 14. } else { 22. });
    let r = row(ui, if compact { 38. } else { 44. });
    let action = Rect::from_min_max(pos2(r.right() - 178., r.top()), r.max);
    if r.width() > 465. {
        let p = ui.painter();
        let c = r.left_center() + vec2(9., 0.);
        p.circle_stroke(c, 8., (1.3, theme().dim));
        p.text(c, Align2::CENTER_CENTER, "i", font(ui, 12.), theme().mid);
        let galley = p.layout(
            hint.into(),
            FontId::proportional(13.),
            theme().mid,
            r.width() - 222.,
        );
        p.galley(c + vec2(17., -galley.size().y / 2.), galley, theme().mid);
    }
    button(ui, action, title, symbol, true, enabled)
}

fn open(ui: &mut Ui, path: &mut Location, id: Option<Uuid>, v: &View) -> Option<Command> {
    if let Some(item) = v.recent.iter().find(|r| Some(r.id) == id) {
        ui.label(RichText::new(&item.name).font(font(ui, 19.)));
        ui.add_space(12.);
    }
    ui.label(
        RichText::new(tr(
            "Choose the folder that contains scene.json, or enter the full path of that file.",
            "scene.json dosyasını içeren klasörü seçin veya dosyanın tam yolunu girin.",
        ))
        .size(15.)
        .color(theme().mid),
    );
    ui.add_space(28.);
    heading_row(ui, tr("Project location", "Proje konumu"));
    location(ui, path, 40.);
    if footer(
        ui,
        false,
        tr(
            "The project will be added to My projects.",
            "Açtığınız proje Projelerim listesine eklenir.",
        ),
        tr("Open the project", "Projeyi aç"),
        Icon::Folder,
        !path.folder.trim().is_empty(),
    ) {
        return Some(Command::Open(path.folder.trim().into(), id));
    }
    None
}

fn location(ui: &mut Ui, path: &mut Location, h: f32) {
    let fields = row(ui, h);
    let (mut field, browse_button) = fields.split_left_right_at_x(fields.right() - 108.);
    field.max.x -= 10.;
    if ui
        .place(
            field,
            entry(
                &mut path.folder,
                "folder",
                tr("Folder path", "Klasör yolu"),
                true,
            ),
        )
        .changed()
    {
        path.browser = None;
    }
    icon(
        ui.painter(),
        field.left_center() + vec2(20., 0.),
        18.,
        Icon::Folder,
        theme().mid,
    );
    let browsing = path.browser.is_some();
    if button(
        ui,
        browse_button,
        if browsing {
            tr("Close", "Kapat")
        } else {
            tr("Browse", "Göz at")
        },
        if browsing { Icon::Close } else { Icon::Folder },
        false,
        true,
    ) {
        if browsing {
            path.browser = None
        } else {
            #[cfg(windows)]
            if path.drives.is_empty() {
                path.drives = ('A'..='Z')
                    .filter(|drive| PathBuf::from(format!("{drive}:/")).is_dir())
                    .collect();
            }
            browse(path);
        }
    }
    if let Some(dirs) = &path.browser {
        let mut next = None;
        ui.add_space(8.);
        Frame::new()
            .inner_margin(12)
            .corner_radius(7)
            .fill(surface())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.;
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("Parent folder", "Üst klasör")).clicked() {
                        next = PathBuf::from(&path.folder).parent().map(PathBuf::from);
                    }
                    #[cfg(windows)]
                    for drive in &path.drives {
                        if ui.button(format!("{drive}:")).clicked() {
                            next = Some(PathBuf::from(format!("{drive}:/")));
                        }
                    }
                });
                ui.separator();
                ScrollArea::vertical()
                    .id_salt(("folders", &path.folder))
                    .max_height(154.)
                    .show(ui, |ui| {
                        for dir in dirs {
                            if let Some(name) = dir.file_name() {
                                let r = row(ui, 28.);
                                let response = click(ui, r, dir);
                                if response.hovered() || response.has_focus() {
                                    ui.painter().rect_filled(r, 4, HOVER);
                                }
                                icon(
                                    ui.painter(),
                                    r.left_center() + vec2(14., 0.),
                                    17.,
                                    Icon::Folder,
                                    CYAN,
                                );
                                label(
                                    &ui.painter_at(r),
                                    r.left_center() + vec2(32., 0.),
                                    &name.to_string_lossy(),
                                    14.,
                                    theme().text,
                                );
                                if response.clicked() {
                                    next = Some(dir.clone());
                                }
                            }
                        }
                        if dirs.is_empty() {
                            ui.weak(tr(
                                "No subfolders, or they cannot be read.",
                                "Alt klasör yok veya okunamıyor.",
                            ));
                        }
                    });
            });
        if let Some(folder) = next {
            path.folder = folder.to_string_lossy().into_owned();
            browse(path);
        }
    }
}

fn browse(form: &mut Location) {
    let mut folder = PathBuf::from(&form.folder);
    while !folder.is_dir() && folder.pop() {}
    let mut dirs = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .take(4096)
        .collect::<Vec<_>>();
    dirs.sort();
    form.folder = folder.to_string_lossy().into_owned();
    form.browser = Some(dirs);
}

fn recent(
    ui: &mut Ui,
    v: &View,
    page: &mut Page,
    search: &mut String,
    location: &mut Location,
) -> Option<Command> {
    if v.recent.is_empty() {
        search.clear();
        ui.weak(tr(
            "No projects yet. Choose a template to start.",
            "Henüz proje yok. Bir şablon seçerek başlayabilirsiniz.",
        ));
        return None;
    }
    let r = row(ui, 40.);
    let clear = Rect::from_center_size(r.right_center() - vec2(20., 0.), vec2(32., 32.));
    let mut input = r;
    if !search.is_empty() {
        input.max.x -= 42.;
        let reset = click(ui, clear, "clear_search")
            .on_hover_text(tr("Clear the search", "Aramayı temizle"));
        icon(
            ui.painter(),
            clear.center(),
            18.,
            Icon::Close,
            if reset.hovered() || reset.has_focus() {
                CYAN
            } else {
                theme().mid
            },
        );
        if reset.clicked() {
            search.clear();
        }
    }
    ui.place(
        input,
        entry(
            search,
            "filter",
            tr("Search by name or location", "Proje adı veya konum ara"),
            true,
        ),
    );
    icon(
        ui.painter(),
        r.left_center() + vec2(20., 0.),
        18.,
        Icon::Search,
        theme().mid,
    );
    ui.add_space(24.);
    let r = row(ui, 26.);
    let date_x = r.right() - 275.;
    label(
        ui.painter(),
        r.left_center(),
        tr("Recently opened", "Son açılanlar"),
        14.,
        theme().mid,
    );
    if r.width() > 555. {
        label(
            ui.painter(),
            pos2(date_x, r.center().y),
            tr("Last opened", "Son açılış"),
            13.,
            theme().mid,
        );
    }
    ui.add_space(7.);
    let normalize = |s: &str| s.replace('İ', "i").to_lowercase().replace('ı', "i");
    let query = normalize(search.trim());
    let mut found = false;
    let mut command = None;
    for item in &v.recent {
        let path = item.folder.to_string_lossy();
        if !query.is_empty()
            && !normalize(&item.name).contains(&query)
            && !normalize(&path).contains(&query)
        {
            continue;
        }
        found = true;
        let r = row(ui, 76.);
        let p = ui.painter();
        line(p, r, r.top());
        let body = Rect::from_min_max(r.min, r.max - vec2(127., 0.));
        let response = click(ui, body, ("project", item.id)).on_hover_text(path.as_ref());
        if response.hovered() || response.has_focus() {
            p.rect_filled(body.shrink(2.), 6, surface());
        }
        let color = if item.missing { RED } else { CYAN };
        let center = r.left_center() + vec2(29., 0.);
        p.rect_filled(
            Rect::from_center_size(center, vec2(40., 40.)),
            8,
            if item.missing { surface() } else { SELECTED },
        );
        icon(
            p,
            center,
            23.,
            Icon::Primitive(rengine_core::Shape::Cube),
            color,
        );
        let mut text_area = body;
        if r.width() > 555. {
            text_area.max.x = date_x - 16.;
            let date = rengine_ai::provider::profiles::local(item.opened);
            label(
                p,
                pos2(date_x, r.center().y),
                date.get(..16).unwrap_or(&date),
                13.,
                theme().mid,
            );
        }
        let clipped = ui.painter_at(text_area);
        clipped.text(
            center + vec2(35., -11.),
            Align2::LEFT_CENTER,
            &item.name,
            font(ui, 16.),
            theme().text,
        );
        label(
            &clipped,
            center + vec2(35., 12.),
            if item.missing {
                tr(
                    "The folder or scene.json is missing",
                    "Klasör veya scene.json bulunamadı",
                )
            } else {
                &path
            },
            13.,
            if item.missing { RED } else { theme().mid },
        );
        let change = Rect::from_center_size(r.right_center() - vec2(85., 0.), vec2(88., 32.));
        let locate = click(ui, change, ("locate", item.id))
            .on_hover_text(tr("Change the location", "Konumu değiştir"));
        if locate.hovered() || locate.has_focus() {
            p.rect_filled(change, 6, HOVER);
        }
        p.text(
            change.center(),
            Align2::CENTER_CENTER,
            if item.missing {
                tr("Find folder", "Klasörü bul")
            } else {
                tr("Relocate", "Konum seç")
            },
            FontId::proportional(13.),
            if item.missing { CYAN } else { theme().mid },
        );
        if locate.clicked() || (response.clicked() && item.missing) {
            *page = Page::Open(Some(item.id));
            *location = Location {
                folder: path.into_owned(),
                ..Default::default()
            };
        } else if response.clicked() {
            command = Some(Command::Open(item.folder.clone(), Some(item.id)));
        }
        let remove = Rect::from_center_size(r.right_center() - vec2(17., 0.), vec2(32., 32.));
        let forget = click(ui, remove, ("forget", item.id)).on_hover_text(tr(
            "Remove from this list. The files stay on disk.",
            "Listeden kaldır. Dosyalar diskte kalır.",
        ));
        icon(
            p,
            remove.center(),
            17.,
            Icon::Close,
            if forget.hovered() || forget.has_focus() {
                RED
            } else {
                theme().dim
            },
        );
        if forget.clicked() {
            command = Some(Command::Remove(item.id));
        }
    }
    if !found {
        ui.weak(tr(
            "No project matches your search.",
            "Aramanızla eşleşen proje yok.",
        ));
    }
    command
}
