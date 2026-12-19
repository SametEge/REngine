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
    /// Committed scene.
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

/// Commands to process between the UI pass and scene extraction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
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
}

/// Local, transient state. No drafts, preferences or secrets enter scene data.
#[derive(Default)]
pub struct Panels {
    pub(crate) dialog: Option<Dialog>,
    pub(crate) filter: String,
    pub(crate) expanded: BTreeSet<String>,
    pub(crate) previous: Option<EntityUid>,
    pub(crate) preview: String,
    draft: String,
    drafts: Vec<String>,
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
                    (all.bottom() - (all.height() * 0.158).clamp(106., 142.)).max(top + 1.);
                let view = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
                let header = Rect::from_min_max(all.min, pos2(all.right(), top));
                self.header(ui, header, &model, &mut actions);
                let tree = Rect::from_min_max(pos2(all.left(), top), pos2(left, all.bottom()));
                project::show(&mut child(ui, "tree", tree), self, &model, &mut actions);
                let detail = Rect::from_min_max(view.right_top(), all.max);
                inspector::show(&mut child(ui, "inspector", detail), &model, &mut actions);
                let chat = Rect::from_min_max(view.left_bottom(), pos2(right, all.bottom()));
                self.assistant(&mut child(ui, "draft", chat));
                let response = viewport(ui, view, &model, &mut actions);
                for x in [left, right] {
                    ui.painter().vline(x, top..=all.bottom(), (1., BORDER));
                }
                line(ui.painter(), all, top);
                line(ui.painter(), view, bottom);
                response
            })
            .inner;
        if let Some(dialog) = self.dialog {
            self.modal(ctx, dialog, &model);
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
        if r.width() > 775. {
            p.vline(x + 145., y - 11.0..=y + 11.0, (1., BORDER));
            icon(p, pos2(x + 169., y), 16., Icon::Folder, DIM);
            label(p, pos2(x + 185., y), "Pine Ridge", 14., MID);
        }

        let center = r.center().x;
        let modes = Rect::from_center_size(r.center(), vec2(164., 36.));
        p.rect_filled(modes, 8, INSET);
        for (playing, title, symbol) in [(false, "Edit", Icon::Pen), (true, "Play", Icon::Play)] {
            let rect = Rect::from_center_size(
                pos2(center + if playing { 40. } else { -40. }, y),
                vec2(79., 30.),
            );
            if model.playing == playing {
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
        .on_hover_text("AI provider information")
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

    fn assistant(&mut self, ui: &mut Ui) {
        let r = ui.max_rect().shrink2(vec2(15., 12.));
        let y = r.top() + 11.;
        let p = ui.painter().clone();
        icon(&p, pos2(r.left() + 9., y), 17., Icon::Spark, MINT);
        label(&p, pos2(r.left() + 26., y), "AI Assistant", 15., TEXT);
        if r.width() > 350. {
            label(
                &p,
                pos2(r.left() + 119., y),
                "Offline  /  Phase 2",
                12.,
                DIM,
            );
        }
        let drafts = Rect::from_min_size(pos2(r.right() - 100., y - 12.), vec2(100., 24.));
        if button(
            ui,
            drafts,
            "drafts",
            Icon::File,
            &format!("Drafts ({})", self.drafts.len()),
            false,
        )
        .on_hover_text("Private drafts in this session")
        .clicked()
        {
            self.dialog = Some(Dialog::Drafts);
        }
        let input = Rect::from_min_max(r.min + vec2(0., 34.), r.max);
        p.rect(input, 8, INSET, (1., BORDER), egui::StrokeKind::Inside);
        let editing = Rect::from_min_max(input.min + vec2(11., 4.), input.max - vec2(88., 4.));
        let text = egui::TextEdit::singleline(&mut self.draft)
            .frame(false)
            .char_limit(4096)
            .hint_text("Describe a scene change…")
            .text_color(TEXT)
            .desired_width(editing.width());
        let response = ui.place(editing, text);
        let save = Rect::from_center_size(input.right_center() - vec2(46., 0.), vec2(78., 30.));
        if self.draft.trim().is_empty() {
            p.text(
                save.center(),
                Align2::CENTER_CENTER,
                "Save draft",
                FontId::proportional(13.),
                DIM,
            );
        } else if button(ui, save, "save", Icon::Plus, "Draft", true)
            .on_hover_text("Save privately for this session")
            .clicked()
            || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
        {
            self.drafts.push(std::mem::take(&mut self.draft));
        }
    }

    fn modal(&mut self, ctx: &Context, dialog: Dialog, model: &PanelModel<'_>) {
        let frame = Frame::window(&ctx.style())
            .inner_margin(22)
            .corner_radius(12);
        let modal = egui::Modal::new(egui::Id::new("project_dialog")).frame(frame);
        let response = modal.show(ctx, |ui| self.dialog_contents(ui, dialog, model));
        if response.should_close() {
            self.dialog = None;
        }
    }

    fn dialog_contents(&mut self, ui: &mut Ui, dialog: Dialog, model: &PanelModel<'_>) {
        let ctx = ui.ctx().clone();
        let wide = matches!(dialog, Dialog::Snapshot);
        ui.set_width((if wide { 660.0_f32 } else { 382. }).min(ctx.content_rect().width() - 64.));
        let r = row(ui, 30.);
        let title = match dialog {
            Dialog::Room => "Room details",
            Dialog::Account => "AI account",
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
            Dialog::Account => {
                ui.label(
                    "No AI account is connected. Drafts stay in memory until you close the editor.",
                );
                ui.separator();
                ui.label(concat!(
                    "Phase 2 will add local account connections for OpenAI, ",
                    "Anthropic, Gemini, OpenRouter, Ollama and OpenAI-compatible services."
                ));
                ui.label("Never paste credentials into a draft.");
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
    let mode = if model.playing {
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
