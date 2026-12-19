//! Stateless frame inputs, editor commands and local panel state.

use std::collections::BTreeSet;

use egui::{
    Align2, Color32, Context, FontId, Frame, Rect, Response, Sense, TextureId, Ui, UiBuilder, pos2,
    vec2,
};
use rengine_core::{EntityUid, ProjectSnapshot, Shape, Transform};

use crate::{controls::*, inspector, project};

/// Immutable view of the active project for one UI pass.
pub struct PanelModel<'a> {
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
    /// Optional runtime diagnostic.
    pub status: Option<&'a str>,
}

impl PanelModel<'_> {
    pub(crate) fn read_only(&self) -> bool {
        self.playing || self.assistant.review.as_ref().is_some_and(|r| r.preview)
    }
}

/// Commands to process between the UI pass and scene extraction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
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
    /// Set sRGB color.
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
    /// Commands in presentation order.
    pub actions: Vec<Action>,
}

#[derive(Clone, Copy)]
pub(crate) enum Dialog {
    Room,
    Account,
    Snapshot,
    Drafts,
    Review,
}

/// Local, transient state. No drafts, preferences or secrets enter scene data.
#[derive(Default)]
pub struct Panels {
    pub(crate) dialog: Option<Dialog>,
    pub(crate) filter: String,
    pub(crate) expanded: BTreeSet<String>,
    pub(crate) previous: Option<EntityUid>,
    pub(crate) preview: String,
    pub(super) ai: crate::assistant::Assistant,
    pub(super) draft: String,
    pub(super) drafts: Vec<String>,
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
        if ctx.cumulative_pass_nr() == 0 {
            configure(ctx);
        }
        let mut actions = Vec::new();
        let viewport = egui::CentralPanel::default()
            .frame(Frame::NONE.fill(PANEL))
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
                let bottom =
                    (all.bottom() - (all.height() * 0.158).clamp(119., 142.)).max(top + 1.);
                let view = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
                let header = Rect::from_min_max(all.min, pos2(all.right(), top));
                self.header(ui, header, &model, &mut actions);
                let tree = Rect::from_min_max(pos2(all.left(), top), pos2(left, all.bottom()));
                project::show(&mut child(ui, "tree", tree), self, &model, &mut actions);
                let detail = Rect::from_min_max(view.right_top(), all.max);
                inspector::show(&mut child(ui, "inspector", detail), &model, &mut actions);
                let chat = Rect::from_min_max(view.left_bottom(), pos2(right, all.bottom()));
                self.assistant(&mut child(ui, "draft", chat), &model);
                let response = viewport(ui, view, &model, &mut actions);
                for x in [left, right] {
                    ui.painter().vline(x, top..=all.bottom(), (1., BORDER));
                }
                line(ui.painter(), all, top);
                line(ui.painter(), view, bottom);
                response
            })
            .inner;
        if model.assistant.review.as_ref().is_some_and(|r| !r.preview) {
            self.ai.clear_key(ctx);
            self.dialog = Some(Dialog::Review);
        }
        if let Some(dialog) = self.dialog {
            self.modal(ctx, dialog, &model);
        }
        if !model.playing
            && self.dialog.is_none()
            && !ctx.wants_keyboard_input()
            && !model.assistant.review.as_ref().is_some_and(|r| r.preview)
        {
            ctx.input(|i| {
                if i.modifiers.command {
                    if i.key_pressed(egui::Key::Y)
                        || i.modifiers.shift && i.key_pressed(egui::Key::Z)
                    {
                        actions.push(Action::Redo);
                    } else if i.key_pressed(egui::Key::Z) {
                        actions.push(Action::Undo);
                    }
                }
            });
        }
        self.previous = model.selected;
        PanelOutput { viewport, actions }
    }

    fn header(&mut self, ui: &Ui, r: Rect, model: &PanelModel<'_>, out: &mut Vec<Action>) {
        let p = ui.painter();
        p.rect_filled(r, 0, HEADER);
        let y = r.center().y;
        let x = r.left();
        icon(p, pos2(x + 28., y), 27., Icon::Primitive(Shape::Cube), MINT);
        label(p, pos2(x + 50., y), "REngine", 20., TEXT);
        if r.width() > 1050. {
            p.vline(x + 145., y - 11.0..=y + 11.0, (1., BORDER));
            icon(p, pos2(x + 169., y), 16., Icon::Folder, DIM);
            label(p, pos2(x + 185., y), "Pine Ridge", 14., MID);
        }

        let center = r.center().x;
        let lock = model.assistant.review.as_ref().is_some_and(|r| r.preview);
        for (idx, name, action) in [(0, "Undo", Action::Undo), (1, "Redo", Action::Redo)] {
            let b =
                Rect::from_center_size(pos2(center - 192. + idx as f32 * 62., y), vec2(56., 30.));
            let enabled = model.history[idx] && !model.playing && !lock;
            if enabled {
                let response = click(ui, b, name).on_hover_text(if idx == 0 {
                    "Ctrl+Z"
                } else {
                    "Ctrl+Shift+Z"
                });
                if response.hovered() {
                    p.rect_filled(b, 5, HOVER);
                }
                if response.clicked() {
                    out.push(action);
                }
            }
            p.text(
                b.center(),
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(13.),
                if enabled {
                    TEXT
                } else {
                    DIM.gamma_multiply(0.6)
                },
            );
        }
        let modes = Rect::from_center_size(r.center(), vec2(164., 36.));
        p.rect_filled(modes, 8, INSET);
        for (playing, title, symbol) in [(false, "Edit", Icon::Pen), (true, "Play", Icon::Play)] {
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
                    "Play",
                    FontId::proportional(13.),
                    DIM,
                );
            } else if model.playing == playing {
                let fg = if playing { MINT } else { TEXT };
                p.rect_filled(rect, 5, if playing { ACTIVE } else { HOVER });
                icon(p, rect.center() - vec2(19., 0.), 15., symbol, fg);
                label(p, rect.center() - vec2(5., 0.), title, 13., fg);
            } else {
                let (glyph, name) = if model.playing {
                    (Icon::Stop, "Stop")
                } else {
                    (symbol, title)
                };
                if button(ui, rect, "toggle_mode", glyph, name, !model.playing).clicked() {
                    out.push(Action::TogglePlay);
                }
            }
        }
        let compact = r.width() < 730.;
        let w = if compact { 35. } else { 118. };
        let account = Rect::from_min_size(pos2(r.right() - w - 16., y - 16.), vec2(w, 32.));
        if button(
            ui,
            account,
            "account",
            Icon::Spark,
            if compact { "" } else { "AI Account" },
            false,
        )
        .on_hover_text("AI accounts, Meshy and Blender")
        .clicked()
        {
            self.dialog = Some(Dialog::Account);
        }
        let room_width = if compact { 35. } else { 83. };
        let room = Rect::from_min_size(
            account.min - vec2(room_width + 8., 0.),
            vec2(room_width, 32.),
        );
        if button(
            ui,
            room,
            "room",
            Icon::Users,
            if compact { "" } else { "Room" },
            false,
        )
        .on_hover_text("Session details")
        .clicked()
        {
            self.dialog = Some(Dialog::Room);
        }
    }

    fn modal(&mut self, ctx: &Context, dialog: Dialog, model: &PanelModel<'_>) {
        let frame = Frame::window(&ctx.style())
            .inner_margin(22)
            .corner_radius(12);
        let modal = egui::Modal::new(egui::Id::new("project_dialog")).frame(frame);
        let response = modal.show(ctx, |ui| self.dialog_contents(ui, dialog, model));
        if response.should_close() {
            if matches!(dialog, Dialog::Review)
                && model.assistant.review.as_ref().is_some_and(|r| !r.preview)
                && self.ai.request.is_none()
            {
                self.ai.request = Some(crate::Request::Cancel);
            }
            self.ai.clear_key(ctx);
            self.dialog = None;
        }
    }

    fn dialog_contents(&mut self, ui: &mut Ui, dialog: Dialog, model: &PanelModel<'_>) {
        let ctx = ui.ctx().clone();
        let wide = matches!(dialog, Dialog::Snapshot | Dialog::Review);
        ui.set_width(
            (if wide {
                660.0_f32
            } else if matches!(dialog, Dialog::Account) {
                460.
            } else {
                382.
            })
            .min(ctx.content_rect().width() - 64.),
        );
        let r = row(ui, 30.);
        let title = match dialog {
            Dialog::Room => "Room details",
            Dialog::Account => "Accounts & tools",
            Dialog::Review => "Review details",
            Dialog::Snapshot => "scene.json",
            Dialog::Drafts => "Private drafts",
        };
        label(ui.painter(), r.left_center(), title, 19., TEXT);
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
            Dialog::Room => {
                ui.label("Pine Ridge is running locally on this device.");
                ui.label(format!(
                    "{} objects  /  Revision {}",
                    model.project.entities().len(),
                    model.project.revision()
                ));
                ui.separator();
                ui.label("Rooms, invites and live collaboration are planned for Phase 3.");
            }
            Dialog::Account => self.ai.accounts(ui, model),
            Dialog::Review => {
                if let Some(review) = &model.assistant.review {
                    ui.strong(&review.title);
                    egui::ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() * 0.6)
                        .show(ui, |ui| {
                            ui.label(&review.detail);
                        });
                    if !review.preview {
                        ui.add_space(10.);
                        ui.horizontal(|ui| {
                            if crate::assistant::primary(ui, review.confirm, true) {
                                self.ai.request = Some(crate::Request::Accept);
                                ui.close();
                            }
                            if ui.button("Cancel").clicked() {
                                self.ai.request = Some(crate::Request::Cancel);
                                ui.close();
                            }
                        });
                    }
                }
            }
            Dialog::Snapshot => {
                ui.label("Read-only snapshot of the project in memory");
                egui::ScrollArea::both()
                    .max_height(ctx.content_rect().height() * 0.65)
                    .show(ui, |ui| {
                        ui.monospace(&self.preview);
                    });
            }
            Dialog::Drafts => {
                ui.label(
                    "Saved in this session only. Opening a draft swaps it with your current text.",
                );
                if self.drafts.is_empty() {
                    ui.weak("No saved drafts yet.");
                }
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.55)
                    .show(ui, |ui| {
                        for (i, item) in self.drafts.iter_mut().enumerate() {
                            ui.separator();
                            ui.label(item.as_str());
                            ui.horizontal(|ui| {
                                if ui.button("Open").clicked() {
                                    std::mem::swap(item, &mut self.draft);
                                    if item.is_empty() {
                                        remove = Some(i);
                                    }
                                    ui.close();
                                }
                                if ui.button("Remove").clicked() {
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

fn viewport(ui: &Ui, r: Rect, model: &PanelModel<'_>, out: &mut Vec<Action>) -> Response {
    let p = ui.painter().with_clip_rect(r);
    let hit = ui.interact(r, ui.id().with("view"), Sense::click_and_drag());
    p.image(
        model.texture,
        r,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        Color32::WHITE,
    );
    let bar = Rect::from_min_size(r.min + vec2(12., 12.), vec2(181., 32.));
    p.rect(bar, 7, HEADER, (1., BORDER), egui::StrokeKind::Inside);
    let mode = if model.assistant.review.as_ref().is_some_and(|r| r.preview) {
        "Preview"
    } else if model.playing {
        "Playtest"
    } else {
        "Perspective"
    };
    icon(
        &p,
        bar.left_center() + vec2(16., 0.),
        15.,
        Icon::Primitive(Shape::Cube),
        MINT,
    );
    label(&p, bar.left_center() + vec2(30., 0.), mode, 13., TEXT);
    for (offset, symbol, tip, action) in [
        (131., Icon::Grid, "Toggle grid", Action::ToggleGrid),
        (164., Icon::Reset, "Reset camera", Action::ResetCamera),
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
                MINT
            } else {
                MID
            },
        );
        if response.clicked() {
            out.push(action);
        }
    }
    let hints = if model.playing && model.selected.is_none() {
        "RMB  Orbit     WASD  Fly     Esc  Stop"
    } else if model.playing {
        "Arrows  Move test object     RMB  Orbit     Esc  Stop"
    } else if r.width() > 485. {
        "RMB  Orbit     WASD  Fly     Wheel  Zoom     F  Focus"
    } else {
        "RMB  Orbit    WASD  Fly    F  Focus"
    };
    let text = model.status.unwrap_or(hints);
    let color = if model.status.is_some() { RED } else { MID };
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
    p.rect_filled(
        box_rect,
        6,
        Color32::from_rgba_unmultiplied(16, 20, 28, 220),
    );
    p.galley(box_rect.min + vec2(12., 6.5), g, color);
    hit
}
