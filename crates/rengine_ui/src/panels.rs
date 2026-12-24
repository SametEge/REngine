//! Stateless frame inputs, editor commands and local panel state.

use std::{borrow::Cow, collections::BTreeSet};

use egui::{
    Align2, Color32, Context, FontId, Frame, Painter, Pos2, Rect, Response, Sense, TextureId, Ui,
    UiBuilder, layers::ShapeIdx, pos2, vec2,
};
use rengine_core::{Components, EntityUid, ProjectSnapshot, Shape, Transform};

use crate::{controls::*, inspector, project};

/// One line of feedback below the viewport. The text stays in English until it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Editor-owned English text, possibly with a file or object name.
    pub text: Cow<'static, str>,
    /// Something did not work and may need attention.
    pub failed: bool,
}

impl Notice {
    /// Confirm a completed action.
    pub fn info(text: impl Into<Cow<'static, str>>) -> Self {
        Self {
            text: text.into(),
            failed: false,
        }
    }
    /// Explain a refused or failed action.
    pub fn error(text: impl Into<Cow<'static, str>>) -> Self {
        Self {
            text: text.into(),
            failed: true,
        }
    }
}

/// Immutable view of the active project for one UI pass.
pub struct PanelModel<'a> {
    /// Project center and current document status.
    pub home: &'a crate::hub::View,
    /// Local accounts and pending work.
    pub assistant: &'a crate::AssistantView,
    /// Availability of Undo and Redo, respectively.
    pub history: [bool; 2],
    /// Committed scene or temporary preview.
    pub project: &'a ProjectSnapshot,
    /// Object highlighted by the controller.
    pub selected: Option<EntityUid>,
    /// Whether a playtest is running.
    pub playing: bool,
    /// Registered scene target.
    pub texture: TextureId,
    /// Current grid visibility.
    pub grid: bool,
    /// Latest runtime feedback.
    pub status: Option<&'a Notice>,
}

impl PanelModel<'_> {
    pub(crate) fn read_only(&self) -> bool {
        self.playing
            || self.assistant.review.as_ref().is_some_and(|r| r.preview)
            || self.home.room.view_only()
    }
}

/// Objects in the add menu that carry a component instead of a visible shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    /// A plain parent for other objects.
    Empty,
    /// Controls the sun.
    Light,
    /// The view when Play starts.
    Camera,
    /// The controlled character of a pickup game.
    Player,
    /// A text line shown during Play.
    Hud,
}

impl Host {
    /// Menu order.
    pub const ALL: [Self; 5] = [
        Self::Empty,
        Self::Light,
        Self::Camera,
        Self::Player,
        Self::Hud,
    ];
    /// What an object without a shape of its own stands for.
    pub fn of(components: &Components) -> Option<Self> {
        [
            (components.camera, Self::Camera),
            (components.light, Self::Light),
            (components.hud, Self::Hud),
            (components.empty, Self::Empty),
        ]
        .into_iter()
        .find_map(|(set, host)| set.then_some(host))
    }
    /// Default object name in the language of the editor.
    pub fn label(self, turkish: bool) -> &'static str {
        match (self, turkish) {
            (Self::Empty, false) => "Empty object",
            (Self::Empty, true) => "Boş nesne",
            (Self::Light, false) => "Light",
            (Self::Light, true) => "Işık",
            (Self::Camera, false) => "Camera",
            (Self::Camera, true) => "Kamera",
            (Self::Player, false) => "Player",
            (Self::Player, true) => "Oyuncu",
            (Self::Hud, _) => "HUD",
        }
    }
}

/// Commands to process between the UI pass and scene extraction.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Open, create, duplicate or configure scenes.
    Scene(rengine_core::SceneCommand),
    /// Choose a file for library, chat or reimport.
    Import(bool, Option<EntityUid>),
    /// Cancel pending import.
    CancelImport,
    /// Select or clear chat attachment.
    Attach(Option<EntityUid>),
    /// Preview an offline instruction.
    Local(String),
    /// Change logical path or import settings.
    Resource(EntityUid, rengine_core::Resource),
    /// Place a library asset.
    Place(EntityUid),
    /// Remove an unused library asset.
    Unlink(EntityUid),
    /// Change transform tool.
    Tool(u8, bool, bool),
    /// Make this the main object and keep the rest of the selection.
    Extend(EntityUid),
    /// Add to or remove from the selection.
    Toggle(EntityUid),
    /// Move the object, or the selection it belongs to, below another object.
    Parent(EntityUid, Option<EntityUid>),
    /// Collect the selection below a new empty object.
    Group(EntityUid),
    /// Dissolve a group and keep its members where they are.
    Ungroup(EntityUid),
    /// Hide or show the selection with everything below it.
    Hide(EntityUid, bool),
    /// Lock or unlock the selection with everything below it.
    Lock(EntityUid, bool),
    /// Duplicate selected objects.
    Duplicate(EntityUid),
    /// Copy selected objects locally.
    Copy(EntityUid),
    /// Insert copied objects.
    Paste,
    /// Replace object fields.
    Edit(EntityUid, rengine_core::SceneEntity),
    /// Set directional lighting.
    Sun(rengine_core::Lighting),
    /// Toggle navigation mode.
    Fly,
    /// Create a component host.
    Create(Host),
    /// Place an unbound gold pickup.
    AddPickup,
    /// Edit a collectible's touch rule.
    Pickup(EntityUid, Option<u8>),
    /// Undo one local edit.
    Undo,
    /// Reapply one edit.
    Redo,
    /// Replace the local selection.
    Select(Option<EntityUid>),
    /// Add an object to the current project.
    Spawn(Shape),
    /// Remove the target.
    Delete(EntityUid),
    /// Update the entire pose.
    Transform(EntityUid, Transform),
    /// Set the sRGB color of the object, or of the selection it belongs to.
    Color(EntityUid, [f32; 3]),
    /// Frame an object in the viewport.
    Focus(EntityUid),
    /// Return to the initial orbit.
    ResetCamera,
    /// Start or stop local simulation.
    TogglePlay,
    /// Change floor grid visibility.
    ToggleGrid,
}

/// Viewport hit target and commands produced in this pass.
pub struct PanelOutput {
    /// Scene image response, in logical points.
    pub viewport: Response,
    /// Place directly above the scene image, below the toolbar, for shapes that need the camera.
    pub overlay: Option<ShapeIdx>,
    /// Commands in presentation order.
    pub actions: Vec<Action>,
}

#[derive(Clone, Copy)]
pub(crate) enum Dialog {
    Settings,
    Room,
    Account,
    Connect,
    Snapshot,
    Drafts,
    Review,
    Export,
    Skills,
}

/// Local, transient state. No drafts, preferences or secrets enter scene data.
#[derive(Default)]
pub struct Panels {
    pub(crate) logo: Option<egui::TextureHandle>,
    pub(crate) hub: crate::hub::State,
    pub(crate) graphics: crate::graphics::State,
    pub(crate) file_request: Option<crate::hub::Command>,
    high_contrast: Option<bool>,
    pub(crate) prefs: crate::preferences::Editor,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) asset_filter: String,
    pub(crate) thumbnails: std::collections::BTreeMap<EntityUid, egui::TextureHandle>,
    pub(crate) filter: String,
    pub(crate) expanded: BTreeSet<String>,
    confirm_delete: Option<EntityUid>,
    pub(crate) previous: Option<EntityUid>,
    pub(crate) preview: String,
    pub(super) ai: crate::assistant::Assistant,
    pub(crate) skills: crate::skills::State,
    pub(crate) connect: crate::connect::State,
    pub(crate) room: crate::room::State,
    pub(super) draft: String,
    pub(super) drafts: Vec<String>,
    pub(crate) export: crate::export::Form,
}

fn child(ui: &mut Ui, id: &str, rect: Rect) -> Ui {
    let mut sub = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(id));
    sub.set_clip_rect(rect.intersect(ui.clip_rect()));
    sub.spacing_mut().item_spacing.y = 0.;
    sub
}

impl Panels {
    /// Compose the native editor and leave camera input to the controller.
    pub fn show(&mut self, ctx: &Context, model: PanelModel<'_>) -> PanelOutput {
        let user = &model.assistant.settings.user;
        if self.high_contrast != Some(user.high_contrast) || ctx.cumulative_pass_nr() == 0 {
            configure(ctx, user.high_contrast);
            self.high_contrast = Some(user.high_contrast);
        }
        crate::locale::with_display(user.turkish, user.high_contrast, || self.draw(ctx, model))
    }

    fn draw(&mut self, ctx: &Context, model: PanelModel<'_>) -> PanelOutput {
        if self.logo.is_none() || ctx.cumulative_pass_nr() == 0 {
            self.logo = crate::app_icon().map(|image| {
                let size = [image.width() as usize, image.height() as usize];
                ctx.load_texture(
                    "Kanat",
                    egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
                    egui::TextureOptions::LINEAR,
                )
            });
        }
        if model.home.screen != crate::hub::Screen::Editor {
            return self.home_screen(ctx, &model);
        }
        self.hub.project_title = model.home.name().into();
        self.skills.begin(&model.home.skills);
        self.resume_connect(&model);
        if self.dialog.is_none()
            && !model.playing
            && model.assistant.review.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma))
        {
            self.open_settings(model.assistant);
        }
        let mut actions = Vec::new();
        let (viewport, overlay) = egui::CentralPanel::default()
            .frame(Frame::NONE.fill(theme().panel))
            .show(ctx, |ui| {
                let all = ui.max_rect();
                let top = all.top() + 54.;
                let left = all.left()
                    + (all.width() * 0.177)
                        .clamp(184., 272.)
                        .min(all.width() * 0.24);
                let right = all.right()
                    - (all.width() * 0.2)
                        .clamp(229., 302.)
                        .min(all.width() * 0.29);
                let height = self.chat_height(ui, all, left, right, &model);
                let bottom = (all.bottom() - height).max(top + 1.);
                let view = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
                let header = Rect::from_min_max(all.min, pos2(all.right(), top));
                self.header(ui, header, &model, &mut actions);
                let tree = Rect::from_min_max(pos2(all.left(), top), pos2(left, all.bottom()));
                project::show(&mut child(ui, "tree", tree), self, &model, &mut actions);
                let detail = Rect::from_min_max(view.right_top(), all.max);
                inspector::show(&mut child(ui, "inspector", detail), &model, &mut actions);
                let chat = Rect::from_min_max(view.left_bottom(), pos2(right, all.bottom()));
                self.assistant(&mut child(ui, "draft", chat), &model, &mut actions);
                let response = viewport(ui, view, &model, &mut actions);
                self.room_overlay(ui, view, &model);
                for x in [left, right] {
                    ui.painter()
                        .vline(x, top..=all.bottom(), (1., theme().border));
                }
                line(ui.painter(), all, top);
                line(ui.painter(), view, bottom);
                response
            })
            .inner;
        if model.assistant.review.as_ref().is_some_and(|r| !r.preview) {
            self.ai.clear_key(ctx);
            self.dialog = Some(Dialog::Review);
        } else if model.assistant.review.is_none() && matches!(self.dialog, Some(Dialog::Review)) {
            // A program can withdraw its own proposal.
            self.dialog = None;
        }
        if let Some(dialog) = self.dialog {
            self.modal(ctx, dialog, &model);
        } else {
            let area = viewport.rect;
            self.graphics.ask(ctx, area, &model.home.graphics);
        }
        if !model.playing
            && model.assistant.settings.user.shortcuts
            && self.dialog.is_none()
            && !model.assistant.review.as_ref().is_some_and(|r| r.preview)
        {
            // Saving works everywhere. In a text field, undo belongs to the text.
            let typing = ctx.wants_keyboard_input();
            ctx.input(|i| {
                if i.modifiers.command {
                    if i.key_pressed(egui::Key::S) {
                        self.file_request = Some(crate::hub::Command::Save);
                    } else if typing {
                    } else if i.key_pressed(egui::Key::Y)
                        || i.modifiers.shift && i.key_pressed(egui::Key::Z)
                    {
                        actions.push(Action::Redo);
                    } else if i.key_pressed(egui::Key::Z) {
                        actions.push(Action::Undo);
                    }
                }
            });
        }
        if self.dialog.is_none()
            && !ctx.wants_keyboard_input()
            && model.assistant.settings.user.shortcuts
        {
            ctx.input(|i| {
                use egui::Key;
                if !model.read_only()
                    && (i.modifiers.command && i.key_pressed(Key::V)
                        || i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))))
                {
                    actions.push(Action::Paste);
                }
                let Some(id) = model.selected else {
                    return;
                };
                if i.key_pressed(Key::F) {
                    actions.push(Action::Focus(id));
                }
                if !model.read_only() {
                    if i.key_pressed(Key::Delete) && !actions.contains(&Action::Delete(id)) {
                        actions.push(Action::Delete(id));
                    }
                    if i.modifiers.command && i.key_pressed(Key::D) {
                        actions.push(Action::Duplicate(id));
                    }
                    if i.modifiers.command && i.key_pressed(Key::G) {
                        actions.push(if i.modifiers.shift {
                            Action::Ungroup(id)
                        } else {
                            Action::Group(id)
                        });
                    }
                    if i.modifiers.command && i.key_pressed(Key::C)
                        || i.events.contains(&egui::Event::Copy)
                    {
                        actions.push(Action::Copy(id));
                    }
                }
            });
        }
        actions.retain(|a| {
            if let Action::Delete(id) = a
                && (!model.home.extra.is_empty()
                    || model
                        .project
                        .entities()
                        .values()
                        .any(|d| d.components.parent == Some(*id))
                    || model
                        .project
                        .entities()
                        .get(id)
                        .is_some_and(|d| d.gameplay.is_some() || matches!(d.shape, Shape::Mesh(_))))
            {
                self.confirm_delete = Some(*id);
                return false;
            }
            true
        });
        if let Some(id) = self.confirm_delete {
            if model.selected != Some(id) || model.read_only() {
                self.confirm_delete = None;
            } else {
                let response = egui::Modal::new("delete".into()).show(ctx, |ui| {
                    ui.set_width(350.);
                    ui.spacing_mut().item_spacing.y = 10.;
                    ui.heading(tr("Delete the selection?", "Seçim silinsin mi?"));
                    ui.label(tr(
                        "The selected objects, their children and linked rules will be removed. Source files stay in the project, and you can undo this.",
                        "Seçili nesneler, alt nesneleri ve bağlı kuralları kaldırılır. Kaynak dosyalar projede kalır, bu işlemi geri alabilirsiniz.",
                    ));
                    ui.horizontal(|ui| {
                        if ui.button(tr("Cancel", "Vazgeç")).clicked() {
                            ui.close();
                        }
                        let delete = egui::RichText::new(tr("Delete", "Sil")).color(RED);
                        if ui.button(delete).clicked() {
                            actions.push(Action::Delete(id));
                            ui.close();
                        }
                    });
                });
                if response.should_close() {
                    self.confirm_delete = None;
                }
            }
        }
        self.previous = model.selected;
        PanelOutput {
            viewport,
            overlay: Some(overlay),
            actions,
        }
    }

    fn header(&mut self, ui: &Ui, r: Rect, model: &PanelModel<'_>, out: &mut Vec<Action>) {
        let p = ui.painter();
        // Tint the brand and account ends of the toolbar, keeping the mode switch neutral.
        let mut band = egui::Mesh::default();
        for (x, color) in [
            (r.left(), Color32::from_rgb(20, 39, 63)),
            (r.left() + 260., theme().header),
            (r.right() - 260., theme().header),
            (r.right(), Color32::from_rgb(30, 26, 55)),
        ] {
            band.colored_vertex(pos2(x, r.top()), color);
            band.colored_vertex(pos2(x, r.bottom()), color);
        }
        for i in [0, 2, 4] {
            band.add_triangle(i, i + 1, i + 2);
            band.add_triangle(i + 1, i + 3, i + 2);
        }
        p.add(band);
        let y = r.center().y;
        let x = r.left();
        if let Some(logo) = &self.logo {
            p.image(
                logo.id(),
                Rect::from_center_size(pos2(x + 30., y), vec2(34., 34.)),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        let small = r.width() < 1150.;
        if !small || model.playing {
            label(p, pos2(x + 54., y), "REngine", 21., theme().text);
        }
        if !model.playing {
            let start = if small { 49. } else { 144. };
            let w = if small { 74. } else { 84. };
            let back = Rect::from_min_size(pos2(x + start, y - 15.), vec2(w, 30.));
            if button(
                ui,
                back,
                "home",
                Icon::Folder,
                tr("Projects", "Projeler"),
                false,
            )
            .on_hover_text(tr("Project Center", "Proje Merkezi"))
            .clicked()
            {
                self.file_request = Some(crate::hub::Command::Center);
            }
            let save = Rect::from_min_size(pos2(back.right() + 3., y - 15.), vec2(w + 6., 30.));
            let name = if model.home.dirty {
                tr("Save *", "Kaydet *")
            } else {
                tr("Save", "Kaydet")
            };
            if button(ui, save, "save", Icon::File, name, false)
                .on_hover_text("Ctrl+S")
                .clicked()
            {
                self.file_request = Some(crate::hub::Command::Save);
            }
        }

        let center = r.center().x;
        let lock = model.assistant.review.as_ref().is_some_and(|r| r.preview);
        for (idx, name, action) in [
            (0, tr("Undo", "Geri al"), Action::Undo),
            (1, tr("Redo", "Yinele"), Action::Redo),
        ] {
            let b =
                Rect::from_center_size(pos2(center - 205. + idx as f32 * 72., y), vec2(68., 30.));
            let enabled = model.history[idx] && !model.playing && !lock;
            if enabled {
                let response = click(ui, b, ("history", idx)).on_hover_text(
                    if !model.assistant.settings.user.shortcuts {
                        name
                    } else if idx == 0 {
                        "Ctrl+Z"
                    } else {
                        "Ctrl+Shift+Z"
                    },
                );
                if response.hovered() {
                    p.rect_filled(b, 5, HOVER);
                }
                if response.clicked() {
                    out.push(action);
                }
            }
            let color = if enabled {
                theme().text
            } else {
                theme().dim.gamma_multiply(0.78)
            };
            let arrow = if idx == 0 { Icon::Undo } else { Icon::Redo };
            icon(p, b.center() - vec2(19., 0.), 15., arrow, color);
            label(p, b.center() - vec2(5., 0.), name, 13., color);
        }
        let modes = Rect::from_center_size(r.center(), vec2(164., 36.));
        p.rect(
            modes,
            9,
            theme().inset,
            (1., theme().border),
            egui::StrokeKind::Inside,
        );
        for (playing, title, symbol) in [
            (false, tr("Edit", "Düzenle"), Icon::Pen),
            (true, tr("Play", "Oynat"), Icon::Play),
        ] {
            let rect = Rect::from_center_size(
                pos2(center + if playing { 40. } else { -40. }, y),
                vec2(79., 30.),
            );
            if playing
                && !model.playing
                && (model.assistant.busy || model.assistant.review.is_some())
            {
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    title,
                    FontId::proportional(13.),
                    theme().dim,
                );
            } else if model.playing == playing {
                let fg = if playing { CYAN } else { theme().text };
                p.rect_filled(rect, 5, if playing { ACTIVE } else { HOVER });
                button_label(p, rect, symbol, title, fg);
            } else {
                let (glyph, name) = if model.playing {
                    (Icon::Stop, tr("Stop", "Durdur"))
                } else {
                    (symbol, title)
                };
                if button(ui, rect, "toggle_mode", glyph, name, !model.playing).clicked() {
                    out.push(Action::TogglePlay);
                }
            }
        }
        self.settings_button(
            ui,
            Rect::from_min_size(pos2(r.right() - 48., y - 16.), vec2(32., 32.)),
            model,
        );
        // Two buttons lose their words before the export or a connected program loses its place.
        let room_width = crate::room::button_width(&model.home.room, false);
        let free = r.right() - modes.right() - 118. - 56. - room_width - 24.;
        let sign = crate::connect::sign_width(ui, &model.home.connect);
        let compact = r.width() < 790. || free < crate::export::NARROW + sign;
        let w = if compact { 35. } else { 118. };
        let account = Rect::from_min_size(pos2(r.right() - w - 56., y - 16.), vec2(w, 32.));
        if button(
            ui,
            account,
            "account",
            Icon::Spark,
            if compact {
                ""
            } else {
                tr("AI Account", "YZ hesabı")
            },
            false,
        )
        .on_hover_text(tr(
            "AI accounts, Meshy and Blender",
            "Yapay zekâ hesapları, Meshy ve Blender",
        ))
        .clicked()
        {
            self.ai.usage_tab(ui.ctx());
            self.dialog = Some(Dialog::Account);
        }
        let room_width = crate::room::button_width(&model.home.room, compact);
        let room = Rect::from_min_size(
            account.min - vec2(room_width + 8., 0.),
            vec2(room_width, 32.),
        );
        self.room_button(ui, room, &model.home.room, compact);
        let space = Rect::from_min_max(
            pos2(modes.right() + 8., room.top()),
            room.left_bottom() - vec2(8., 0.),
        );
        let space = self.export_button(ui, space, model);
        self.connect_badge(ui, space, model);
    }

    pub(crate) fn modal(&mut self, ctx: &Context, dialog: Dialog, model: &PanelModel<'_>) {
        let frame = Frame::window(&ctx.style())
            .inner_margin(if matches!(dialog, Dialog::Settings) {
                0
            } else {
                22
            })
            .corner_radius(12);
        let modal = egui::Modal::new(egui::Id::new("project_dialog")).frame(frame);
        let response = modal.show(ctx, |ui| self.dialog_contents(ui, dialog, model));
        if response.should_close() {
            let outside = response.backdrop_response.clicked();
            if matches!(dialog, Dialog::Export) && !self.leave_export(&model.home.export, outside) {
                return;
            }
            if matches!(dialog, Dialog::Review)
                && model.assistant.review.as_ref().is_some_and(|r| !r.preview)
                && self.ai.request.is_none()
            {
                self.ai.request = Some(crate::Request::Cancel);
            }
            if matches!(dialog, Dialog::Skills) {
                self.skills.leave(&model.home.skills);
            }
            if matches!(dialog, Dialog::Room) {
                self.room.closed(ctx, &model.home.room);
            }
            self.ai.clear_key(ctx);
            self.dialog = None;
        }
    }

    fn dialog_contents(&mut self, ui: &mut Ui, dialog: Dialog, model: &PanelModel<'_>) {
        let ctx = ui.ctx().clone();
        let title = match dialog {
            Dialog::Settings => return self.settings_contents(ui, model),
            Dialog::Account => return self.ai.accounts(ui, model, self.logo.as_ref()),
            Dialog::Room => return self.room_dialog(ui, model),
            Dialog::Export => return self.export_contents(ui, model),
            Dialog::Skills => return self.skills_contents(ui, model),
            Dialog::Connect => return self.connect_contents(ui, model),
            Dialog::Review => tr("Review details", "İnceleme ayrıntıları"),
            Dialog::Snapshot => "scene.json",
            Dialog::Drafts => tr("Private drafts", "Özel taslaklar"),
        };
        let wide = matches!(dialog, Dialog::Snapshot | Dialog::Review);
        ui.set_width((if wide { 660.0_f32 } else { 382. }).min(ctx.content_rect().width() - 64.));
        let r = row(ui, 30.);
        label(ui.painter(), r.left_center(), title, 19., theme().text);
        if button(
            ui,
            Rect::from_center_size(r.right_center() - vec2(14., 0.), vec2(28., 28.)),
            "dismiss",
            Icon::Close,
            "",
            false,
        )
        .clicked()
        {
            ui.close();
        }
        ui.add_space(10.);
        match dialog {
            Dialog::Settings
            | Dialog::Account
            | Dialog::Room
            | Dialog::Export
            | Dialog::Skills
            | Dialog::Connect => {}
            Dialog::Review => {
                if let Some(review) = &model.assistant.review {
                    let external = model.home.connect.proposal.as_ref();
                    if let Some(proposal) = external {
                        crate::connect::headline(ui, proposal);
                    }
                    ui.strong(crate::locale::feedback(&review.title));
                    egui::ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() * 0.6)
                        .show(ui, |ui| {
                            ui.label(crate::connect::changes(review, &model.home.connect));
                        });
                    if !review.preview || external.is_some() {
                        ui.add_space(10.);
                        ui.horizontal(|ui| {
                            if crate::assistant::primary(
                                ui,
                                crate::locale::status(review.confirm),
                                true,
                            ) {
                                self.ai.request = Some(crate::Request::Accept);
                                ui.close();
                            }
                            let refuse = if review.preview {
                                tr("Discard", "Vazgeç")
                            } else {
                                tr("Cancel", "İptal")
                            };
                            if ui.button(refuse).clicked() {
                                self.ai.request = Some(crate::Request::Cancel);
                                ui.close();
                            }
                        });
                    }
                }
            }
            Dialog::Snapshot => {
                ui.label(tr(
                    "Read-only snapshot of the project in memory",
                    "Bellekteki projenin salt okunur görüntüsü",
                ));
                egui::ScrollArea::both()
                    .max_height(ctx.content_rect().height() * 0.65)
                    .show(ui, |ui| {
                        ui.monospace(&self.preview);
                    });
            }
            Dialog::Drafts => {
                ui.label(
                    tr("Saved in this session only. Opening a draft swaps it with your current text.", "Taslaklar yalnızca bu oturumda saklanır. Taslağı açtığınızda mevcut metninizle yer değiştirir."),
                );
                if self.drafts.is_empty() {
                    ui.weak(tr("No saved drafts yet.", "Henüz kayıtlı taslak yok."));
                }
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.55)
                    .show(ui, |ui| {
                        for (i, item) in self.drafts.iter_mut().enumerate() {
                            ui.separator();
                            ui.label(item.as_str());
                            ui.horizontal(|ui| {
                                if ui.button(tr("Open", "Aç")).clicked() {
                                    std::mem::swap(item, &mut self.draft);
                                    if item.is_empty() {
                                        remove = Some(i);
                                    }
                                    ui.close();
                                }
                                if ui.button(tr("Remove", "Kaldır")).clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                    });
                if let Some(i) = remove {
                    self.drafts.remove(i);
                }
            }
        }
    }
}

/// Radius of the symbol of an object without a shape, in points.
pub const MARKER: f32 = 14.;

/// Draw that symbol in the viewport. Its size does not depend on the distance.
pub fn marker(p: &Painter, center: Pos2, host: Host, selected: bool) {
    let color = match host {
        _ if selected => CYAN,
        Host::Light => Color32::from_rgb(255, 217, 92),
        _ => TEXT,
    };
    let edge = if selected {
        (2., CYAN)
    } else {
        (1., MID.gamma_multiply(0.6))
    };
    p.circle(center, MARKER, INSET.gamma_multiply(0.88), edge);
    icon(p, center, 15., Icon::Host(host), color);
}

/// Outline a drop target and explain what releasing the pointer there will do.
pub fn drop_hint(ctx: &Context, area: Rect, center: Pos2, text: &str, accepted: bool) {
    let p = ctx.debug_painter();
    let color = if accepted { CYAN } else { RED };
    p.rect(
        area.shrink(2.),
        8,
        color.gamma_multiply(0.06),
        (2., color),
        egui::StrokeKind::Inside,
    );
    let text = p.layout(
        text.to_owned(),
        FontId::proportional(15.),
        TEXT,
        (area.width() - 44.).max(90.),
    );
    let pill = Rect::from_center_size(center, text.size() + vec2(28., 16.));
    p.rect(pill, 8, INSET, (1., color), egui::StrokeKind::Inside);
    p.galley(pill.min + vec2(14., 8.), text, TEXT);
}

/// Whether the scene `r` is too narrow for the tools beside the view, so that they stand below it.
pub(crate) fn tools_below(r: Rect, model: &PanelModel<'_>) -> bool {
    !model.playing && !model.read_only() && r.width() <= 570.
}

fn viewport(
    ui: &Ui,
    r: Rect,
    model: &PanelModel<'_>,
    out: &mut Vec<Action>,
) -> (Response, ShapeIdx) {
    let p = ui.painter().with_clip_rect(r);
    let hit = ui.interact(r, ui.id().with("view"), Sense::click_and_drag());
    p.image(
        model.texture,
        r,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        Color32::WHITE,
    );
    let overlay = p.add(egui::Shape::Noop);
    if let Some(waiting) = model.home.graphics.waiting {
        let text = p.layout(
            waiting.text().to_owned(),
            FontId::proportional(15.),
            MID,
            (r.width() - 44.).clamp(90., 460.),
        );
        let place = Rect::from_center_size(r.center(), text.size());
        p.galley(place.min, text, MID);
    }
    if !model.read_only() {
        hit.context_menu(|ui| {
            if let Some(id) = model.selected {
                project::object_menu(ui, model, id, out)
            } else {
                project::primitive_menu(ui, model, out)
            }
        });
    }
    let bar = Rect::from_min_size(r.min + vec2(12., 12.), vec2(254., 32.));
    p.rect(
        bar,
        8,
        theme().header,
        (1., theme().field),
        egui::StrokeKind::Inside,
    );
    p.vline(
        bar.left() + 113.,
        bar.top() + 7. ..=bar.bottom() - 7.,
        (1., theme().border),
    );
    let mode = if model.assistant.review.as_ref().is_some_and(|r| r.preview) {
        tr("Preview", "Önizleme")
    } else if model.playing {
        tr("Playtest", "Oyun testi")
    } else if model.home.room.view_only() {
        tr("View only", "İzleme")
    } else {
        tr("Perspective", "Perspektif")
    };
    icon(
        &p,
        bar.left_center() + vec2(16., 0.),
        15.,
        Icon::Primitive(Shape::Cube),
        CYAN,
    );
    label(
        &p,
        bar.left_center() + vec2(30., 0.),
        mode,
        13.,
        theme().text,
    );
    for (offset, symbol, tip, action) in [
        (
            131.,
            Icon::Grid,
            tr("Toggle grid", "Izgarayı göster veya gizle"),
            Action::ToggleGrid,
        ),
        (
            164.,
            Icon::Reset,
            tr("Reset camera", "Kamerayı sıfırla"),
            Action::ResetCamera,
        ),
    ] {
        let b = Rect::from_center_size(bar.left_center() + vec2(offset, 0.), vec2(30., 28.));
        let response = click(ui, b, tip).on_hover_text(tip);
        if response.hovered() {
            p.rect_filled(b, 5, HOVER);
        }
        icon(
            &p,
            b.center(),
            16.,
            symbol,
            if action == Action::ToggleGrid && model.grid {
                CYAN
            } else {
                theme().mid
            },
        );
        if response.clicked() {
            out.push(action);
        }
    }
    let fly = Rect::from_center_size(bar.left_center() + vec2(216., 0.), vec2(69., 26.));
    let active = model.home.fly;
    let button = click(ui, fly, "fly").on_hover_text(tr(
        "Look with the mouse · Move with WASD · Space up · Shift down · Esc or click to exit",
        "Fareyle bakın · WASD ile ilerleyin · Boşluk yükselir · Shift alçalır · Çıkmak için Esc veya tık",
    ));
    p.rect_filled(
        fly,
        5,
        if active {
            CYAN
        } else if button.hovered() {
            HOVER
        } else {
            ACTIVE
        },
    );
    p.text(
        fly.center(),
        Align2::CENTER_CENTER,
        tr("Fly", "Uçuş"),
        FontId::proportional(14.),
        if active { theme().inset } else { theme().text },
    );
    if button.clicked() {
        out.push(Action::Fly);
    }
    if let Some(game) = model.home.score.filter(|s| s.won || s.goal > 0) {
        let points = format!("{} {} / {}", tr("Score", "Skor"), game.points, game.goal);
        let caption = match (game.won, game.goal > 0) {
            (true, true) => format!("{}   •   {points}", tr("You won!", "Kazandın!")),
            (true, false) => tr("You won!", "Kazandın!").into(),
            _ => points,
        };
        let center = if game.won {
            r.center()
        } else {
            pos2(r.left() + 81., r.top() + 69.)
        };
        let size = if game.won {
            vec2(270., 58.)
        } else {
            vec2(138., 32.)
        };
        p.rect(
            Rect::from_center_size(center, size),
            9,
            theme().header,
            (1., CYAN),
            egui::StrokeKind::Inside,
        );
        p.text(
            center,
            Align2::CENTER_CENTER,
            caption,
            FontId::proportional(if game.won { 20. } else { 15. }),
            CYAN,
        );
    }
    if model.playing {
        let mut y = 0.;
        for d in model
            .project
            .entities()
            .values()
            .filter(|d| d.components.hud && !d.components.hidden)
            .take(6)
        {
            p.text(
                r.center_top() + vec2(0., 58. + y),
                Align2::CENTER_TOP,
                &d.name,
                FontId::proportional(20.),
                CYAN,
            );
            y += 25.;
        }
    } else if !model.read_only() {
        let (tool, local, snap) = model.home.tools;
        let start = if tools_below(r, model) {
            bar.left_bottom() + vec2(0., 6.)
        } else {
            bar.right_top() + vec2(6., 0.)
        };
        for (i, (name, tip)) in [
            (
                tr("Move", "Taşı"),
                tr(
                    "Move along an arrow, or drag the object over the ground",
                    "Oktan tutup taşıyın veya nesneyi zeminde sürükleyin",
                ),
            ),
            (
                tr("Rotate", "Döndür"),
                tr(
                    "Turn around a ring, or drag the object sideways",
                    "Halkadan tutup döndürün veya nesneyi yana sürükleyin",
                ),
            ),
            (
                tr("Scale", "Ölçek"),
                tr(
                    "Stretch from a box, or drag the object to scale all sides",
                    "Kutudan tutup uzatın, tüm yönler için nesneyi sürükleyin",
                ),
            ),
            if local {
                (
                    tr("Local", "Yerel"),
                    tr(
                        "Handles follow the object’s rotation",
                        "Tutamaçlar nesnenin yönünü izler",
                    ),
                )
            } else {
                (
                    tr("World", "Dünya"),
                    tr(
                        "Handles follow the world axes",
                        "Tutamaçlar dünya eksenlerini izler",
                    ),
                )
            },
            (
                if tool == 1 { "15°" } else { "0.25" },
                tr("Snap to even steps", "Eşit adımlara yapış"),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::from_min_size(start + vec2(i as f32 * 52., 1.), vec2(51., 30.));
            let resp = click(ui, b, ("tool", i)).on_hover_text(tip);
            let on = tool as usize == i || i == 3 && local || i == 4 && snap;
            p.rect_filled(
                b,
                4,
                if on {
                    ACTIVE
                } else if resp.hovered() {
                    HOVER
                } else {
                    theme().header
                },
            );
            p.text(
                b.center(),
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(12.),
                if on { CYAN } else { theme().text },
            );
            if resp.clicked() {
                out.push(Action::Tool(
                    if i < 3 { i as u8 } else { tool },
                    local ^ (i == 3),
                    snap ^ (i == 4),
                ));
            }
        }
    }
    let beside = !model.read_only() && !tools_below(r, model);
    let tools = if beside { 532. } else { 266. };
    crate::graphics::overlay(&p, r, tools, &model.home.graphics);
    let hints = if active {
        tr(
            "WASD  Move     Space  Up     Shift  Down     Esc / Click  Exit",
            "WASD  İlerle     Boşluk  Yüksel     Shift  Alçal     Esc / Tık  Çık",
        )
    } else if let Some(game) = model.home.score {
        let open = game.points < game.goal;
        match (game.won, open, game.finish) {
            (true, ..) => tr(
                "Esc  Stop and keep editing",
                "Esc  Durdur ve düzenlemeye dön",
            ),
            (_, true, true) => tr(
                "WASD or click the ground   •   Collect the coins, then reach the finish",
                "WASD veya zemine tıkla   •   Altınları topla ve bitişe ulaş",
            ),
            (_, true, false) => tr(
                "WASD or click the ground   •   Collect the coins",
                "WASD veya zemine tıkla   •   Altınları topla",
            ),
            (_, false, true) => tr(
                "WASD or click the ground   •   Reach the finish",
                "WASD veya zemine tıkla   •   Bitişe ulaş",
            ),
            (_, false, false) => tr(
                "WASD or click the ground  Move     Shift  Run     Esc  Stop",
                "WASD veya zemine tıkla  Hareket     Shift  Koş     Esc  Durdur",
            ),
        }
    } else if model.playing && model.assistant.controlling_player {
        tr(
            "WASD / Arrows  Move     Shift  Run     Space  Jump     Esc  Stop",
            "WASD / Oklar  Hareket     Shift  Koş     Boşluk  Zıpla     Esc  Durdur",
        )
    } else if model.playing && model.selected.is_none() {
        tr(
            "Right button  Orbit     WASD  Fly     Esc  Stop",
            "Sağ tuş  Döndür     WASD  Uç     Esc  Durdur",
        )
    } else if model.playing {
        tr(
            "Arrows  Move test object     Right button  Orbit     Esc  Stop",
            "Oklar  Test nesnesini taşı     Sağ tuş  Döndür     Esc  Durdur",
        )
    } else if r.width() > 485. {
        tr(
            "Right button  Orbit     WASD  Fly     Wheel  Zoom     F  Focus",
            "Sağ tuş  Döndür     WASD  Uç     Tekerlek  Yakınlaştır     F  Odaklan",
        )
    } else {
        tr(
            "Right button  Orbit    WASD  Fly    F  Focus",
            "Sağ tuş  Döndür    WASD  Uç    F  Odaklan",
        )
    };
    let alternate;
    let hints = if !active
        && model.playing
        && model.project.alternate_keys()
        && (model.home.score.is_some() || model.assistant.controlling_player)
    {
        alternate = hints.replace("WASD", "ZQSD");
        alternate.as_str()
    } else {
        hints
    };
    let hints = if !model.home.missing.is_empty() {
        tr(
            "Missing 3D asset · Restore the model file of the red box in the assets folder.",
            "Eksik 3B varlık · Kırmızı kutunun model dosyasını assets klasörüne geri yükleyin.",
        )
    } else {
        hints
    };
    let text = model
        .status
        .map_or_else(|| hints.into(), |s| crate::locale::feedback(&s.text));
    let color = match model.status {
        Some(notice) if notice.failed => RED,
        Some(_) => CYAN,
        None => theme().mid,
    };
    let g = p.layout(
        text.into(),
        FontId::proportional(12.),
        color,
        (r.width() - 32.).max(1.),
    );
    let box_rect = Rect::from_center_size(
        r.center_bottom() - vec2(0., g.size().y / 2. + 17.),
        g.size() + vec2(24., 13.),
    );
    p.rect_filled(box_rect, 6, Color32::from_rgba_unmultiplied(9, 16, 32, 227));
    p.galley(box_rect.min + vec2(12., 6.5), g, color);
    (hit, overlay)
}
