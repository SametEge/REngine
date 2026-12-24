//! Resizable conversation dock. Engine jobs and credentials stay with the host.
use super::*;
use crate::Action;
use egui::{Align, Frame, Key, Label, Layout, Rect, Sense, UiBuilder, pos2};
use provider::chat::Role;
use rengine_core::Shape;

#[derive(Default)]
pub(crate) struct Composer {
    height: Option<f32>,
    collapsed: bool,
    context: Attachments,
    model_edit: Option<crate::ChatChoice>,
    search: String,
    defaults: Option<(bool, bool)>,
    focus: bool,
}

impl Panels {
    /// Refresh defaults only when they change. Keep manually pinned references.
    pub fn sync_preferences(&mut self, prefs: &crate::Settings) {
        let c = &mut self.ai.chat;
        let next = (prefs.project.attach_scene, prefs.project.follow_selection);
        if c.defaults.is_none_or(|prev| prev.0 != next.0) {
            c.context.scene = next.0;
        }
        if c.defaults.is_none_or(|prev| prev.1 != next.1) {
            c.context.selection = next.1;
        }
        c.defaults = Some(next);
    }

    /// Draft and attachments used for the next local context estimate.
    pub fn context_input(&self) -> (&str, &Attachments) {
        (&self.draft, &self.ai.chat.context)
    }

    /// Forget the instruction after its local preview was applied.
    pub fn finish_draft(&mut self) {
        self.draft.clear();
    }

    /// Continue typing in the message field.
    pub(crate) fn focus_draft(&mut self) {
        self.ai.chat.collapsed = false;
        self.ai.chat.focus = true;
    }

    /// Recover a draft that failed local preflight, keeping any newer draft.
    pub fn restore_prompt(&mut self, prompt: String) {
        if self.draft.is_empty() {
            self.draft = prompt;
        } else if self.draft != prompt {
            self.drafts.push(prompt);
        }
    }
}

fn short(value: &str, n: usize) -> String {
    if value.chars().count() <= n {
        value.into()
    } else {
        format!("{}…", value.chars().take(n - 1).collect::<String>())
    }
}

fn band(ui: &mut Ui, id: &str, rect: Rect) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(id));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(6., 4.);
    child
}

fn model_picker(ui: &mut Ui, panels: &mut Panels, v: &AssistantView, enabled: bool) {
    let c = v.desired();
    let narrow = ui.available_width() < 860.;
    let caption = if v.active.is_some() {
        VIOLET
    } else {
        theme().mid
    };
    let name = if narrow {
        short(&c.model, 14)
    } else {
        format!(
            "{} / {}",
            short(c.provider.label(), 11),
            short(&c.model, 19)
        )
    };
    let a = &mut panels.ai;
    ui.add_enabled_ui(enabled, |ui| {
        let button = ui.button(RichText::new(format!("{name}     ")).color(caption));
        let menu = egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.spacing_mut().item_spacing.y = 5.;
                ui.set_width(300.);
                if ui
                    .button(tr("Usage & accounts…", "Kullanım ve hesaplar…"))
                    .clicked()
                {
                    a.usage_tab(ui.ctx());
                    panels.dialog = Some(Dialog::Account);
                    ui.close();
                }
                ui.strong(tr("Provider and model", "Sağlayıcı ve model"));
                ui.weak(if v.choice.is_some() {
                    tr("This conversation", "Bu sohbet")
                } else {
                    tr("Project default", "Proje varsayılanı")
                });
                let next = a.chat.model_edit.get_or_insert_with(|| c.clone());
                crate::preferences::model_fields(
                    ui,
                    &mut next.provider,
                    &mut next.model,
                    true,
                    v,
                    &mut a.chat.search,
                    &mut a.request,
                );
                let valid = crate::safe_model_id(&next.model);
                let changed = c.provider != next.provider || c.model != next.model;
                if !valid {
                    ui.colored_label(
                        RED,
                        tr(
                            "Enter a valid model ID.",
                            "Geçerli bir model kimliği girin.",
                        ),
                    );
                }
                if next.provider != c.provider && !v.shared.contains(&next.provider) {
                    ui.weak(tr(
                        "Sharing project data requires approval before sending.",
                        "Proje verileri gönderilmeden önce onayınız istenir.",
                    ));
                }
                if primary(
                    ui,
                    tr("Use for this conversation", "Bu sohbette kullan"),
                    valid && changed,
                ) {
                    a.request = Some(Request::SelectModel(next.provider, next.model.clone()));
                    ui.close();
                }
                if ui
                    .add_enabled(
                        v.choice.is_some(),
                        Button::new(tr("Use project default", "Proje varsayılanına dön")),
                    )
                    .clicked()
                {
                    a.request = Some(Request::FollowProject);
                    ui.close();
                }
                ui.separator();
                if let Some((p, m)) = &v.active {
                    ui.colored_label(CYAN, format!("{}  /  {m}", p.label()));
                    ui.weak(crate::locale::feedback(&v.connection_reason));
                }
                let next = next.clone();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            valid,
                            Button::new(tr("Use saved account", "Kayıtlı hesabı kullan")),
                        )
                        .clicked()
                    {
                        a.request = Some(Request::UseSaved(next.provider, next.model.clone()));
                        ui.close();
                    }
                    if ui.button(tr("Connect…", "Bağlan…")).clicked() {
                        let target = next.clone();
                        a.prepare_account(ui.ctx(), target);
                        panels.dialog = Some(Dialog::Account);
                        ui.close();
                    }
                });
            });
        if menu.is_none() {
            a.chat.model_edit = None;
            a.chat.search.clear();
        }
        let button = button.on_hover_text(format!(
            "{} / {}\n{}",
            c.provider.label(),
            c.model,
            tr(
                "Provider and model · this conversation",
                "Sağlayıcı ve model · bu sohbet"
            )
        ));
        icon(
            ui.painter(),
            button.rect.right_center() - vec2(11., 0.),
            13.,
            Icon::Down,
            caption,
        );
    });
}

fn reasoning_picker(ui: &mut Ui, panels: &mut Panels, v: &AssistantView, free: bool) {
    let mut c = v.desired();
    let old = c.effort;
    ui.add_enabled_ui(free, |ui| {
        crate::preferences::effort_picker(ui, &mut c, v.settings.user.allow_tools, true)
    });
    if old != c.effort && free {
        panels.ai.request = Some(Request::Effort(c.effort));
    }
}

/// Width of a button with this caption, together with the gap behind it.
fn footprint(ui: &Ui, caption: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = ui
        .painter()
        .layout_no_wrap(caption.to_owned(), font, theme().text);
    text.size().x + ui.spacing().button_padding.x * 2. + ui.spacing().item_spacing.x
}

/// The first of these captions that fits into `space`.
fn fitting(ui: &Ui, space: f32, captions: impl IntoIterator<Item = String>) -> Option<String> {
    let mut captions = captions.into_iter();
    captions.find(|caption| footprint(ui, caption) <= space)
}

fn context_picker(ui: &mut Ui, ctx: &mut Attachments, model: &PanelModel<'_>, space: f32) {
    let selected = model
        .selected
        .filter(|_| ctx.selection)
        .and_then(|id| model.project.entities().get(&id));
    let start = if ctx.scene {
        tr("Scene", "Sahne")
    } else {
        tr("Context", "Bağlam")
    };
    let pins = match ctx.pins.len() {
        0 => String::new(),
        count => format!(" +{count}"),
    };
    let bare = format!("+  {start}{pins}");
    let named = selected.into_iter().flat_map(|object| {
        let name = object.name.rsplit(" / ").next().unwrap_or(&object.name);
        [16, 8, 4].map(|length| format!("+  {start} · {}{pins}", short(name, length)))
    });
    let caption = fitting(ui, space, named).unwrap_or(bare);
    ui.menu_button(RichText::new(caption).color(theme().mid), |ui| {
        ui.set_width(288.);
        ui.strong(tr("Attach to chat", "Sohbete ekle"));
        crate::controls::tick(ui, &mut ctx.scene, tr("Scene · lighting and up to 128 objects", "Sahne · ışık ve en fazla 128 nesne"));
        crate::controls::tick(ui, &mut ctx.selection, tr("Follow the current selection", "Geçerli seçimi izle"));
        ui.weak(tr("Pin up to 8 objects or assets across turns. Only metadata is sent.", "Sohbet boyunca en fazla 8 nesne veya varlık sabitleyin. Yalnızca üst veriler gönderilir."));
        ui.separator();
        ScrollArea::vertical()
            .id_salt("references")
            .max_height(180.)
            .show(ui, |ui| {
                let mut items: Vec<_> = model.project.entities().iter().collect();
                items.sort_by_key(|(id, d)| {
                    (
                        Some(**id) != model.selected,
                        !matches!(d.shape, Shape::Mesh(_)),
                        &d.name,
                    )
                });
                for (&id, data) in items {
                    let pinned = ctx.pins.contains(&id);
                    let label = if matches!(data.shape, Shape::Mesh(_)) {
                        format!("{} · {}", tr("Asset", "Varlık"), data.name)
                    } else {
                        data.name.clone()
                    };
                    ui.push_id(id, |ui| {
                        let mut check = pinned;
                        let place = pinned || ctx.pins.len() < 8;
                        let one = egui::Checkbox::new(&mut check, short(&label, 38));
                        let one = crate::controls::hollow(ui, 3, |ui| ui.add_enabled(place, one));
                        if one.on_hover_text(&label).changed() {
                            if check {
                                ctx.pins.push(id)
                            } else {
                                ctx.pins.retain(|other| *other != id)
                            }
                        }
                    });
                }
            });
    });
}

impl Panels {
    pub(crate) fn chat_height(
        &mut self,
        ui: &mut Ui,
        all: Rect,
        left: f32,
        right: f32,
        model: &PanelModel<'_>,
    ) -> f32 {
        let extra = self.skill_line_height(model);
        let c = &mut self.ai.chat;
        if c.collapsed || model.playing {
            return 40.;
        }
        let v = model.assistant;
        // A proposal alone needs no more room than the field for a message, which it replaces.
        // The scene with the preview would become smaller just when somebody wants to see it.
        let active =
            !v.chat.is_empty() || v.busy || v.error || !v.message.is_empty() || v.history_warning;
        let min = extra + if active { 190. } else { 122. };
        let max = (all.height() - 222.).max(min);
        let normal = if active {
            (all.height() * 0.34).max(250.)
        } else if all.height() < 720. {
            124. + extra
        } else {
            165. + extra
        };
        let h = c.height.unwrap_or(normal).clamp(min, max);
        let y = all.bottom() - h;
        let drag = ui
            .interact(
                Rect::from_min_max(pos2(left, y - 1.), pos2(right, y + 7.)),
                ui.id().with("chat-height"),
                Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if drag.dragged()
            && let Some(pos) = drag.interact_pointer_pos()
        {
            c.height = Some((all.bottom() - pos.y + 3.).clamp(min, max));
        }
        c.height.unwrap_or(normal).clamp(min, max)
    }

    pub(crate) fn assistant(
        &mut self,
        ui: &mut Ui,
        model: &PanelModel<'_>,
        actions: &mut Vec<Action>,
    ) {
        let v = model.assistant;
        ui.painter().rect_filled(ui.max_rect(), 0, theme().header);
        let area = ui.max_rect().shrink2(vec2(12., 0.));
        let folded = self.ai.chat.collapsed || model.playing;
        if !folded {
            ui.painter().rect_filled(
                Rect::from_center_size(area.center_top() + vec2(0., 4.), vec2(42., 3.)),
                2,
                theme().border,
            );
        }
        let mut header = band(
            ui,
            "chat-header",
            Rect::from_min_size(area.min + vec2(0., 8.), vec2(area.width(), 29.)),
        );
        let free = !model.playing && !v.busy && v.review.is_none();
        // Whether the drafts found no place in the bar and move into the history.
        let mut drafts = false;
        header.horizontal_centered(|ui| {
            let (r, hit) = ui.allocate_exact_size(vec2(94., 26.), Sense::click());
            let p = ui.painter();
            icon(p, r.left_center() + vec2(9., 0.), 17., Icon::Spark, VIOLET);
            label(
                p,
                r.left_center() + vec2(23., 0.),
                tr("Chat", "Sohbet"),
                14.,
                theme().text,
            );
            icon(
                p,
                r.right_center() - vec2(11., 0.),
                14.,
                if folded { Icon::Right } else { Icon::Down },
                theme().mid,
            );
            if hit
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tr(
                    "Collapse or expand chat",
                    "Sohbeti daralt veya genişlet",
                ))
                .clicked()
                && !model.playing
            {
                self.ai.chat.collapsed = !folded;
            }
            if model.playing {
                ui.weak(tr(
                    "Stop Play to continue chatting.",
                    "Sohbete devam etmek için oyunu durdurun.",
                ));
                return;
            }
            ui.separator();
            if free
                && ui
                    .small_button(tr("+ File", "+ Dosya"))
                    .on_hover_text(tr(
                        "Attach a local file · Nothing is sent",
                        "Yerel dosya ekle · Gönderilmez",
                    ))
                    .clicked()
            {
                actions.push(Action::Import(true, None));
            }
            if let Some(r) = model
                .home
                .attachment
                .and_then(|id| model.project.resources().get(&id))
            {
                if ui
                    .button(format!("{}  ×", short(&r.name, 18)))
                    .on_hover_text(tr("Remove the attachment", "Yerel eki kaldır"))
                    .clicked()
                {
                    actions.push(Action::Attach(None));
                }
            } else if folded || v.review.is_some() {
                model_picker(ui, self, v, free);
                super::context::control(ui, self, v, free);
            } else {
                // These two always stand at the right end. The rest shares what they leave.
                let end = footprint(ui, tr("History", "Geçmiş"))
                    + footprint(ui, tr("Skills", "Beceriler"));
                if area.width() < 860. {
                    let space = ui.available_width() - end;
                    drafts = !self.attachments_and_drafts(ui, model, space);
                }
                let space = ui.available_width() - end;
                self.usage_button(ui, v, space);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if folded && v.busy {
                    if ui.button(tr("Stop", "Durdur")).clicked() {
                        self.ai.request = Some(Request::Cancel)
                    }
                    ui.spinner();
                } else if folded && v.review.is_some() {
                    if ui.button(tr("Review", "İncele")).clicked() {
                        self.ai.chat.collapsed = false;
                    }
                    if let Some(proposal) = &model.home.connect.proposal {
                        crate::connect::origin(ui, proposal);
                    }
                } else {
                    ui.add_enabled_ui(free, |ui| {
                        ui.menu_button(tr("History", "Geçmiş"), |ui| {
                            ui.set_width(235.);
                            ui.strong(&self.hub.project_title);
                            if ui
                                .button(tr("+  New conversation", "+  Yeni sohbet"))
                                .clicked()
                            {
                                self.ai.request = Some(Request::Conversation(None));
                                ui.close();
                            }
                            if drafts {
                                let caption = self.drafts_caption();
                                ui.menu_button(caption, |ui| self.draft_entries(ui));
                                ui.separator();
                            }
                            if v.threads.is_empty() {
                                ui.weak(tr(
                                    "Earlier chats will appear here.",
                                    "Önceki sohbetler burada görünür.",
                                ));
                            }
                            ScrollArea::vertical().max_height(180.).show(ui, |ui| {
                                for (i, t) in v.threads.iter().enumerate() {
                                    if ui.button(short(t, 32)).on_hover_text(t).clicked() {
                                        self.ai.request = Some(Request::Conversation(Some(i)));
                                        ui.close();
                                    }
                                }
                            });
                        });
                        ui.menu_button(tr("Skills", "Beceriler"), |ui| {
                            ui.set_width(220.);
                            self.skill_menu(ui, &model.home.skills);
                            for (tab, label) in [
                                (
                                    Tool::Meshy,
                                    if v.meshy.is_some() {
                                        tr("Meshy · Connected", "Meshy · Bağlı")
                                    } else {
                                        tr("Meshy · Setup", "Meshy · Kurulum")
                                    },
                                ),
                                (
                                    Tool::Blender,
                                    if v.blender.is_some() {
                                        tr("Blender · Ready", "Blender · Hazır")
                                    } else {
                                        tr("Blender · Setup", "Blender · Kurulum")
                                    },
                                ),
                            ] {
                                if ui.button(label).clicked() {
                                    self.ai.tab = tab;
                                    self.dialog = Some(Dialog::Account);
                                    ui.close();
                                }
                            }
                            let programs = crate::connect::menu_label(&model.home.connect);
                            if ui.button(programs).clicked() {
                                self.open_connect();
                                ui.close();
                            }
                        });
                        if !folded
                            && model.history[0]
                            && ui.available_width() > 65.
                            && ui
                                .button(tr("Undo", "Geri al"))
                                .on_hover_text(tr(
                                    "Undo last scene edit",
                                    "Son sahne düzenlemesini geri al",
                                ))
                                .clicked()
                        {
                            actions.push(Action::Undo);
                        }
                    });
                }
            });
        });
        if folded {
            return;
        }
        let bottom = area.bottom() - 8.;
        let foot = if v.review.is_some() { 42. } else { 76. };
        let extra = if v.review.is_some() {
            0.
        } else {
            self.skill_line_height(model)
        };
        let transcript = Rect::from_min_max(
            area.min + vec2(0., 40.),
            pos2(area.right(), bottom - foot - extra - 3.),
        );
        if transcript.height() > 12. {
            let mut history = band(ui, "chat-transcript", transcript);
            self.transcript(&mut history, v, free);
        }
        if extra > 0. {
            let line = Rect::from_min_max(
                pos2(area.left(), bottom - foot - extra),
                pos2(area.right(), bottom - foot - 3.),
            );
            self.skill_line(&mut band(ui, "skill-line", line), &model.home.skills);
        }
        let mut composer = band(
            ui,
            "composer",
            Rect::from_min_max(pos2(area.left(), bottom - foot), pos2(area.right(), bottom)),
        );
        if let Some(review) = &v.review {
            composer.horizontal_centered(|ui| {
                if review.preview {
                    if primary(ui, tr("Apply", "Uygula"), true) {
                        self.ai.request = Some(Request::Accept);
                    }
                    if ui.button(tr("Discard", "Vazgeç")).clicked() {
                        self.ai.request = Some(Request::Cancel);
                    }
                    if ui.button(tr("View diff", "Farkları gör")).clicked() {
                        self.dialog = Some(Dialog::Review);
                    }
                }
                ui.colored_label(
                    CYAN,
                    if review.preview {
                        tr("Preview", "Önizleme")
                    } else {
                        tr("Approval needed", "Onay gerekiyor")
                    },
                );
                let mut title = crate::locale::feedback(&review.title).into_owned();
                if let Some(proposal) = &model.home.connect.proposal {
                    crate::connect::origin(ui, proposal);
                    title = crate::connect::heading(&title, proposal);
                }
                ui.add(Label::new(title).truncate())
                    .on_hover_text(crate::connect::changes(review, &model.home.connect));
            });
        } else {
            self.compose(&mut composer, model, actions);
        }
    }

    fn transcript(&mut self, ui: &mut Ui, v: &AssistantView, free: bool) {
        ui.spacing_mut().item_spacing.y = if v.settings.user.compact_chat { 2. } else { 6. };
        ScrollArea::vertical().id_salt("conversation").stick_to_bottom(true).auto_shrink([false,false]).show(ui,|ui|{
            ui.set_width(ui.available_width());
            if v.chat.is_empty() && !v.busy && v.message.is_empty(){
                ui.label(RichText::new(tr("Ask about the scene or describe an edit. Review changes before applying.", "Sahneyle ilgili bir soru sorun veya bir değişiklik tarif edin. Uygulamadan önce önerileri inceleyin.")).size(12.).color(theme().mid));
            }
            for (i,e) in v.chat.iter().enumerate(){
                ui.push_id(i,|ui|{
                    match e.role {
                        Role::Tool=>{
                            Frame::new().fill(theme().panel).corner_radius(5).inner_margin(5).show(ui,|ui|{
                                ui.set_width(ui.available_width());
                                egui::CollapsingHeader::new(RichText::new(crate::locale::tool_title(&e.title)).color(CYAN)).id_salt("result").show(ui,|ui|{
                                    ui.label(crate::locale::review_detail(&e.text));
                                });
                            });
                        }
                        Role::User=>{
                            ui.horizontal(|ui|{
                                ui.colored_label(theme().mid,crate::locale::status(&e.title));
                                if ui.small_button(tr("Edit", "Düzenle")).clicked(){
                                    if !self.draft.is_empty(){self.drafts.push(std::mem::take(&mut self.draft));}
                                    self.draft=e.text.clone();self.ai.chat.focus=true;
                                }
                                if free && v.active.is_some() && ui.small_button(tr("Retry", "Tekrar dene")).on_hover_text(tr("Send again with the current model and context", "Geçerli model ve bağlamla yeniden gönder")).clicked(){
                                    self.ai.request=Some(Request::Ask(e.text.clone(),self.ai.chat.context.clone()));
                                }
                                if !e.objects.is_empty(){
                                    let names=e.objects.iter().map(|(_,name)|name.as_str()).collect::<Vec<_>>().join(", ");
                                    ui.add(Label::new(RichText::new(&names).color(theme().dim).size(12.)).truncate()).on_hover_text(names);
                                }
                                if let Some(used) = &e.skill {
                                    crate::skills::used(ui, used);
                                }
                            });
                            ui.label(&e.text);
                        }
                        Role::Assistant|Role::Notice=>{
                            let color=if e.role==Role::Assistant {VIOLET} else {theme().mid};
                            ui.colored_label(color, if e.role==Role::Notice {crate::locale::status(&e.title)} else {&e.title});
                            ui.label(&e.text);
                        }
                    }
                });
            }
            if !v.stream.is_empty(){ui.colored_label(VIOLET,tr("Responding", "Yanıtlıyor"));ui.label(&v.stream);}
            if !v.message.is_empty() && v.stream.is_empty() && v.review.is_none() {
                ui.horizontal_wrapped(|ui|{
                    if v.busy{ui.spinner();}
                    ui.label(RichText::new(crate::locale::feedback(&v.message)).size(12.).color(if v.error{RED}else{theme().mid}));
                });
            }
            if v.history_warning{ui.colored_label(RED,tr("Chat history is unavailable on disk. This session remains open.", "Diskteki sohbet geçmişine erişilemiyor. Bu oturum açık kalacak."));}
        });
    }

    /// The way to the accounts. The header of the window has one too, so in a narrow bar this
    /// one is the first to go.
    fn usage_button(&mut self, ui: &mut Ui, v: &AssistantView, space: f32) {
        let name = v
            .accounts
            .selected()
            .map(|p| short(&p.name, 16))
            .unwrap_or_else(|| tr("Accounts", "Hesaplar").into());
        let status = if v.accounts.hold.is_some() {
            tr("Waiting", "Bekliyor")
        } else {
            tr("Usage", "Kullanım")
        };
        let captions = [format!("{name} · {status}"), short(&name, 8)];
        let Some(caption) = fitting(ui, space, captions) else {
            return;
        };
        if ui
            .button(RichText::new(caption).color(if v.accounts.hold.is_some() {
                VIOLET
            } else {
                CYAN
            }))
            .on_hover_text(tr("Usage & accounts", "Kullanım ve hesaplar"))
            .clicked()
        {
            self.ai.usage_tab(ui.ctx());
            self.dialog = Some(Dialog::Account);
        }
    }
    /// Offer both within `space`. Returns whether the drafts found a place there.
    fn attachments_and_drafts(&mut self, ui: &mut Ui, model: &PanelModel<'_>, space: f32) -> bool {
        self.ai
            .chat
            .context
            .pins
            .retain(|id| model.project.entities().contains_key(id));
        let before = ui.available_width();
        context_picker(ui, &mut self.ai.chat.context, model, space);
        let space = space - (before - ui.available_width());
        let caption = self.drafts_caption();
        let fits = footprint(ui, &caption) <= space;
        if fits {
            ui.menu_button(caption, |ui| self.draft_entries(ui));
        }
        fits
    }

    fn drafts_caption(&self) -> String {
        format!("{} ({})", tr("Drafts", "Taslaklar"), self.drafts.len())
    }

    fn draft_entries(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(
                !self.draft.trim().is_empty(),
                Button::new(tr("Save draft", "Taslağı kaydet")),
            )
            .clicked()
        {
            self.drafts.push(std::mem::take(&mut self.draft));
            ui.close();
        }
        if ui.button(tr("Open drafts…", "Taslakları aç…")).clicked() {
            self.dialog = Some(Dialog::Drafts);
            ui.close();
        }
    }

    fn compose(&mut self, ui: &mut Ui, model: &PanelModel<'_>, actions: &mut Vec<Action>) {
        let v = model.assistant;
        let area = ui.max_rect();
        let id = egui::Id::new("chat-prompt");
        let focused = ui.memory(|m| m.has_focus(id));
        let naming = self.complete_skill(ui, focused);
        let enter = ui.memory(|m| m.has_focus(id))
            && ui.input_mut(|i| {
                !i.modifiers.shift && i.consume_key(egui::Modifiers::NONE, Key::Enter)
            });
        let border = if ui.memory(|m| m.has_focus(id)) {
            VIOLET
        } else {
            theme().field
        };
        ui.painter().rect(
            area,
            10,
            theme().inset,
            (1., border),
            egui::StrokeKind::Inside,
        );
        let mut input = band(
            ui,
            "message",
            Rect::from_min_max(area.min + vec2(10., 5.), area.right_top() + vec2(-8., 41.)),
        );
        ScrollArea::vertical()
            .id_salt("composer-lines")
            .max_height(36.)
            .show(&mut input, |ui| {
                let response = ui.add(
                    TextEdit::multiline(&mut self.draft)
                        .id(id)
                        .frame(false)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .char_limit(4096)
                        .lock_focus(naming)
                        .hint_text(if model.home.attachment.is_some() {
                            tr(
                                "Write “place it”, “shrink it” or “apply texture”. Nothing is sent.",
                                "“Yere koy”, “küçült” veya “doku uygula” yazın. Dosya gönderilmez.",
                            )
                        } else {
                            tr(
                                "Ask a question or describe a scene change…",
                                "Bir soru sorun veya sahnede istediğiniz değişikliği tarif edin…",
                            )
                        }),
                );
                if std::mem::take(&mut self.ai.chat.focus) {
                    response.request_focus();
                }
            });
        let mut toolbar = band(
            ui,
            "actions",
            Rect::from_min_max(area.left_bottom() + vec2(6., -33.), area.max - vec2(6., 4.)),
        );
        toolbar.horizontal_centered(|ui| {
            model_picker(ui,self,v,!v.busy);
            reasoning_picker(ui,self,v,!v.busy);
            super::context::control(ui,self,v,!v.busy);
            if area.width()>=860. {
                ui.separator();
                self.attachments_and_drafts(ui, model, f32::INFINITY);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if v.busy {
                    if ui
                        .button(if v.tracking { tr("Stop tracking", "Takibi durdur") } else { tr("Stop", "Durdur") })
                        .on_hover_text(tr("Stops local work. Remote jobs can still incur charges.", "Yerel işlemi durdurur. Uzaktaki işlemler ücretlendirilmeye devam edebilir."))
                        .clicked()
                    {
                        self.ai.request = Some(Request::Cancel);
                    }
                } else {
                    let local = matches!(
                        self.draft.split_whitespace().next(),
                        Some("/compact" | "/autocompact" | "/autocombact")
                    );
                    let attached = model.home.attachment.is_some();
                    let skill = self.typed_skill(&model.home.skills).filter(|_| !attached);
                    let connected = attached || v.active.is_some() || local || skill.is_some();
                    let full = !self.draft.trim().is_empty();
                    let action = if attached {
                        tr("Preview", "Önizle")
                    } else if local {
                        tr("Run", "Çalıştır")
                    } else if skill.is_some() {
                        tr("Use", "Kullan")
                    } else if connected {
                        tr("Send", "Gönder")
                    } else {
                        tr("Connect", "Bağlan")
                    };
                    let send = Button::new(RichText::new(action).color(theme().inset).strong())
                        .min_size(vec2(74., 28.))
                        .fill(VIOLET);
                    if ui.add_enabled(!connected || full, send).clicked() || enter && full {
                        if attached {
                            actions.push(Action::Local(self.draft.clone()));
                        } else if let Some(name) = skill {
                            self.use_skill(name);
                            self.draft.clear();
                            self.ai.chat.focus = true;
                        } else if connected {
                            self.ai.request = Some(Request::Ask(
                                self.draft.trim().into(),
                                self.ai.chat.context.clone(),
                            ));
                            self.draft.clear();
                            self.ai.chat.focus = true;
                        } else {
                            if v.accounts.rows.is_empty() {
                                self.ai.prepare_account(ui.ctx(),v.desired());
                            }else{
                                self.ai.usage_tab(ui.ctx());
                            }
                            self.dialog = Some(Dialog::Account);
                        }
                    }
                }
                if ui.available_width() > 163. {
                    ui.label(
                        RichText::new(tr("Shift + Enter for a new line", "Yeni satır için Shift + Enter"))
                            .size(11.)
                            .color(theme().dim),
                    );
                }
            });
        });
    }
}
