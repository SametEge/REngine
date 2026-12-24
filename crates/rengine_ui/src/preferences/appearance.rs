//! Settings-only layout. The form edits a draft until the user saves it.
use super::*;
use egui::{
    Align, Align2, Color32, FontId, Layout, Sense, StrokeKind, TextureHandle, UiBuilder,
    WidgetInfo, WidgetType, pos2,
};

impl Tab {
    const ALL: [Self; 7] = [
        Self::General,
        Self::Graphics,
        Self::Project,
        Self::Chat,
        Self::Context,
        Self::Tools,
        Self::Accounts,
    ];

    fn symbol(self) -> Icon {
        match self {
            Self::General => Icon::Tune,
            Self::Graphics => Icon::Screen,
            Self::Project => Icon::Folder,
            Self::Chat => Icon::Spark,
            Self::Context => Icon::Layers,
            Self::Tools => Icon::Grid,
            Self::Accounts => Icon::Users,
        }
    }

    fn subtitle(self, project: &str) -> String {
        match self {
            Self::General => tr(
                "Applies to every project on this device.",
                "Bu cihazdaki tüm projeler için geçerli.",
            )
            .into(),
            Self::Graphics => tr(
                "Card, picture quality and speed on this device.",
                "Bu cihazda ekran kartı, görüntü kalitesi ve hız.",
            )
            .into(),
            Self::Project => format!("{} · {project}", tr("Current project", "Açık proje")),
            Self::Chat => format!(
                "{} · {project}",
                tr(
                    "Defaults for new conversations",
                    "Yeni sohbetlerin varsayılanları"
                )
            ),
            Self::Context => format!(
                "{} · {project}",
                tr("Conversation memory", "Sohbet belleği")
            ),
            Self::Tools => tr(
                "Choose which tools are available on this device.",
                "Bu cihazda kullanacağınız araçları seçin.",
            )
            .into(),
            Self::Accounts => tr(
                "Manage your local profiles and connections.",
                "Bu cihazdaki profilleri ve bağlantıları yönetin.",
            )
            .into(),
        }
    }
}

fn region(ui: &mut Ui, id: &str, r: Rect) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(r));
    child.set_clip_rect(ui.clip_rect().intersect(r));
    child
}

fn heading(ui: &Ui, at: egui::Pos2, title: &str, size: f32) {
    let family = egui::TextStyle::Heading.resolve(ui.style()).family;
    ui.painter().text(
        at,
        Align2::LEFT_CENTER,
        title,
        FontId::new(size, family),
        theme().text,
    );
}

pub(crate) fn choice(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash,
    text: &str,
    selected: bool,
) -> egui::Response {
    let hit = click(ui, r, id);
    hit.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), selected, text)
    });
    if hit.has_focus() {
        ui.painter()
            .rect_stroke(r.expand(2.), 8, (1.5, CYAN), StrokeKind::Outside);
    }
    follow(hit)
}

fn navigation(ui: &mut Ui, current: &mut Tab) {
    ui.spacing_mut().item_spacing.y = 4.;
    for tab in Tab::ALL {
        if matches!(tab, Tab::Chat | Tab::Accounts) {
            let gap = row(ui, 19.);
            line(ui.painter(), gap.shrink2(vec2(10., 0.)), gap.center().y);
        }
        let r = row(ui, 39.);
        let selected = *current == tab;
        let hit = choice(ui, r, tab as u8, tab.label(), selected);
        let fg = if selected {
            CYAN
        } else if hit.hovered() {
            theme().text
        } else {
            theme().mid
        };
        if selected || hit.hovered() {
            ui.painter()
                .rect_filled(r, 7, if selected { ACTIVE } else { HOVER });
        }
        icon(
            ui.painter(),
            r.left_center() + vec2(20., 0.),
            18.,
            tab.symbol(),
            fg,
        );
        label(
            ui.painter(),
            r.left_center() + vec2(39., 0.),
            tab.label(),
            14.,
            fg,
        );
        if hit.clicked() {
            *current = tab;
        }
    }
}

impl Panels {
    pub(crate) fn settings_contents(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        crate::hub::typography(ui);
        let size = (ui.ctx().content_rect().size() - vec2(36., 36.))
            .min(vec2(870., 640.))
            .max(vec2(300., 270.));
        ui.set_width(size.x);
        let bounds = ui.allocate_exact_size(size, Sense::hover()).0;
        let compact = size.x < 714. || size.y < 454.;
        let rail = if compact { 0. } else { 213. };
        let pad = if compact { 14. } else { 28. };
        let top = if compact { 62. } else { 89. };
        let narrow = size.x < 415.;
        let bottom = bounds.bottom() - if narrow { 99. } else { 69. };
        let left = bounds.left() + rail;
        let p = ui.painter().clone();
        let title = tr("Settings", "Ayarlar");
        if !compact {
            let sidebar = Rect::from_min_max(bounds.min, pos2(left, bottom));
            p.rect_filled(
                sidebar,
                egui::CornerRadius {
                    nw: 12,
                    ..Default::default()
                },
                theme().header,
            );
            p.vline(left, sidebar.y_range(), (1., theme().border));
            if let Some(logo) = &self.logo {
                p.image(
                    logo.id(),
                    Rect::from_min_size(bounds.min + vec2(20., 24.), vec2(30., 30.)),
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            heading(ui, bounds.min + vec2(60., 39.), title, 21.);
            let mut nav = region(
                ui,
                "settings-nav",
                Rect::from_min_max(sidebar.min + vec2(13., 83.), sidebar.max - vec2(13., 8.)),
            );
            ScrollArea::vertical().show(&mut nav, |ui| navigation(ui, &mut self.prefs.tab));
        } else {
            let mut nav = region(
                ui,
                "settings-compact",
                Rect::from_min_max(
                    bounds.min + vec2(pad, 12.),
                    bounds.right_top() + vec2(-54., 52.),
                ),
            );
            nav.horizontal_centered(|ui| {
                ui.strong(title);
                ComboBox::from_id_salt("settings-page")
                    .width(ui.available_width().min(188.))
                    .selected_text(self.prefs.tab.label())
                    .show_ui(ui, |ui| {
                        for tab in Tab::ALL {
                            ui.selectable_value(&mut self.prefs.tab, tab, tab.label());
                        }
                    });
            });
        }
        let close = Rect::from_center_size(bounds.right_top() + vec2(-31., 32.), vec2(30., 30.));
        if button(ui, close, "dismiss", Icon::Close, "", false)
            .on_hover_text(tr("Close (Esc)", "Kapat (Esc)"))
            .clicked()
        {
            ui.close();
        }
        let tab = self.prefs.tab;
        if !compact {
            heading(ui, pos2(left + pad, bounds.top() + 34.), tab.label(), 23.);
            let subtitle = tab.subtitle(model.home.name());
            let clip = Rect::from_min_max(
                pos2(left, bounds.top()),
                pos2(close.left(), bounds.top() + top),
            );
            label(
                &p.with_clip_rect(clip),
                pos2(left + pad, bounds.top() + 61.),
                &subtitle,
                13.,
                theme().mid,
            );
        }
        let draft = &self.prefs.draft;
        let v = model.assistant;
        let project = &draft.project;
        let applied = tab == Tab::Graphics && *draft == v.settings;
        let warning = draft
            .validate(v.preferences.limit(project.provider, &project.model))
            .err()
            .or(v.settings_warning.as_deref())
            .or_else(|| {
                (v.busy || v.review.is_some()).then(|| {
                    tr(
                        "Wait for the current task to finish.",
                        "Etkin işlemin bitmesini bekleyin.",
                    )
                })
            })
            .filter(|_| !applied);
        let mut form_bottom = bottom - 12.;
        let footer_warning = if size.x < 670.
            && let Some(msg) = warning
        {
            let note = p.layout(
                crate::locale::status(msg).into(),
                FontId::proportional(12.),
                RED,
                bounds.width() - 2. * pad,
            );
            form_bottom -= note.size().y + 8.;
            p.galley(pos2(left + pad, form_bottom + 6.), note, RED);
            None
        } else {
            warning
        };
        let body = Rect::from_min_max(
            pos2(left + pad, bounds.top() + top),
            pos2(bounds.right() - pad, form_bottom),
        );
        line(&p, body, body.top());
        let mut form = region(ui, "settings-form", body);
        form.spacing_mut().item_spacing = vec2(8., 9.);
        form.spacing_mut().button_padding = vec2(10., 6.);
        form.spacing_mut().interact_size.y = 30.;
        form.spacing_mut().slider_width = (body.width() - 95.).clamp(100., 340.);
        // The question about a new card has no time to be searched for further up the page.
        if model.home.graphics.trial.is_some() {
            form.add_space(10.);
            self.graphics.trial(&mut form, &model.home.graphics);
        }
        ScrollArea::vertical()
            .id_salt(("settings-page", tab as u8))
            .auto_shrink([false, false])
            .show(&mut form, |ui| {
                ui.set_width(ui.available_width() - 7.);
                ui.add_space(14.);
                if compact {
                    ui.weak(tab.subtitle(model.home.name()));
                }
                self.preference_page(ui, model);
            });
        line(&p, bounds, bottom);
        let footer = Rect::from_min_max(
            pos2(bounds.left() + pad, bottom + 5.),
            bounds.max - vec2(pad, 5.),
        );
        self.settings_footer(
            &mut region(ui, "settings-footer", footer),
            model.assistant,
            narrow,
            footer_warning,
        );
    }

    fn settings_footer(
        &mut self,
        ui: &mut Ui,
        v: &AssistantView,
        compact: bool,
        warning: Option<&str>,
    ) {
        let draft = &mut self.prefs.draft;
        let project = &draft.project;
        let free = !v.busy && v.review.is_none();
        let error = draft
            .validate(v.preferences.limit(project.provider, &project.model))
            .err();
        let changed = *draft != v.settings;
        let graphics = self.prefs.tab == Tab::Graphics;
        let mut suggested = false;
        let mut reset = |ui: &mut Ui, draft: &mut Settings| {
            ui.menu_button(tr("Reset defaults", "Varsayılana dön"), |ui| {
                if graphics {
                    if ui
                        .button(tr("Graphics settings", "Grafik ayarları"))
                        .clicked()
                    {
                        suggested = true;
                        ui.close();
                    }
                    return;
                }
                if ui
                    .button(tr("User settings", "Kullanıcı ayarları"))
                    .clicked()
                {
                    draft.user = Default::default();
                    ui.close();
                }
                if ui
                    .button(tr("Project settings", "Proje ayarları"))
                    .clicked()
                {
                    draft.project = Default::default();
                    ui.close();
                }
            });
        };
        if compact {
            reset(ui, draft);
        }
        ui.horizontal_centered(|ui| {
            if !compact {
                reset(ui, draft);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let main = |text| {
                    Button::new(RichText::new(text).color(INSET).strong())
                        .min_size(vec2(136., 36.))
                        .fill(CYAN)
                };
                if graphics && !changed {
                    if ui.add(main(tr("Done", "Bitti"))).clicked() {
                        ui.close();
                    }
                    let text = tr("Changes apply at once", "Değişiklikler hemen uygulanır");
                    let text = RichText::new(text).size(12.).color(theme().mid);
                    ui.add(egui::Label::new(text).wrap());
                    return;
                }
                let save = main(tr("Save settings", "Ayarları kaydet"));
                let save = ui.add_enabled(free && error.is_none(), save);
                if save.clicked() {
                    self.ai.request = Some(Request::SaveSettings(draft.clone()));
                    ui.close();
                }
                if let Some(w) = error.or(warning) {
                    save.on_disabled_hover_text(w);
                }
                if ui
                    .add_sized([76., 36.], Button::new(tr("Cancel", "İptal")))
                    .clicked()
                {
                    ui.close();
                }
                if let Some(w) = warning {
                    let text = crate::locale::status(w);
                    ui.add(egui::Label::new(RichText::new(text).size(12.).color(RED)).wrap())
                        .on_hover_text(text);
                } else if changed && ui.available_width() > 180. {
                    ui.colored_label(
                        theme().mid,
                        tr("Unsaved changes", "Kaydedilmemiş değişiklikler"),
                    );
                }
            });
        });
        if suggested {
            self.graphics.command = Some(crate::graphics::Command::Reset);
        }
    }
}

pub(crate) fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).size(15.).strong().color(theme().text));
}

pub(crate) fn toggle(ui: &mut Ui, value: &mut bool, title: &str) -> bool {
    let r = row(ui, 38.);
    let hit = choice(ui, r, title, title, *value);
    if hit.clicked() {
        *value = !*value;
    }
    let p = ui.painter();
    let switch = Rect::from_center_size(r.right_center() - vec2(22., 0.), vec2(38., 22.));
    let text = p.layout(
        title.into(),
        FontId::proportional(14.),
        theme().text,
        r.width() - 58.,
    );
    p.galley(
        r.left_center() - vec2(0., text.size().y / 2.),
        text,
        theme().text,
    );
    p.rect_filled(switch, 11, if *value { CYAN } else { theme().field });
    let knob = if *value {
        switch.right_center() - vec2(11., 0.)
    } else {
        switch.left_center() + vec2(11., 0.)
    };
    p.circle_filled(
        knob,
        if hit.hovered() { 8.5 } else { 7.5 },
        if *value || crate::locale::high_contrast() {
            INSET
        } else {
            TEXT
        },
    );
    hit.clicked()
}

pub(super) fn general(ui: &mut Ui, user: &mut crate::UserSettings, art: Option<&TextureHandle>) {
    let r = row(ui, 36.);
    label(
        ui.painter(),
        r.left_center(),
        tr("Interface language", "Arayüz dili"),
        15.,
        theme().text,
    );
    let width = ((r.width() - 100.) / 2.).clamp(62., 95.);
    let group = Rect::from_min_size(r.right_top() - vec2(width * 2., 0.), vec2(width * 2., 36.));
    ui.painter().rect_filled(group, 8, theme().inset);
    for (i, name) in ["English", "Türkçe"].into_iter().enumerate() {
        let selected = user.turkish == (i == 1);
        let item = Rect::from_min_size(group.min + vec2(width * i as f32, 0.), vec2(width, 36.))
            .shrink(3.);
        let hit = choice(ui, item, name, name, selected);
        if selected || hit.hovered() {
            ui.painter()
                .rect_filled(item, 6, if selected { ACTIVE } else { HOVER });
        }
        ui.painter().text(
            item.center(),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(14.),
            if selected { CYAN } else { theme().mid },
        );
        if hit.clicked() {
            user.turkish = i == 1;
        }
    }
    ui.add_space(4.);
    section(ui, tr("Theme", "Tema"));
    let stacked = ui.available_width() < 415.;
    let mut pair = row(ui, if stacked { 278. } else { 145. });
    let gap = 14.;
    let width = if stacked {
        pair.width()
    } else {
        (pair.width() - gap) * 0.5
    };
    for high in [false, true] {
        let title = if high {
            tr("Kanat · High contrast", "Kanat · Yüksek kontrast")
        } else {
            "Kanat"
        };
        let tile = Rect::from_min_size(pair.min, vec2(width, if stacked { 134. } else { 144. }))
            .shrink(1.);
        let selected = user.high_contrast == high;
        let hit = choice(ui, tile, high, title, selected);
        if hit.clicked() {
            user.high_contrast = high;
        }
        theme_preview(ui, tile, art, high);
        let p = ui.painter();
        let c = tile.left_bottom() + vec2(19., -19.);
        let edge = if selected {
            CYAN
        } else if hit.hovered() {
            theme().mid
        } else {
            theme().field
        };
        p.circle_stroke(c, 6.5, (1.5, edge));
        if selected {
            p.circle_filled(c, 3.5, CYAN);
        }
        label(
            p,
            c + vec2(16., 0.),
            title,
            13.5,
            if selected { CYAN } else { theme().text },
        );
        p.rect_stroke(
            tile,
            9,
            (if selected { 1.8 } else { 1. }, edge),
            StrokeKind::Inside,
        );
        pair = pair.translate(if stacked {
            vec2(0., 142.)
        } else {
            vec2(width + gap, 0.)
        });
    }
    ui.add_space(5.);
    ui.separator();
    toggle(
        ui,
        &mut user.shortcuts,
        tr(
            "Enable undo and redo shortcuts",
            "Geri al ve yinele kısayollarını etkinleştir",
        ),
    );
    ui.horizontal_wrapped(|ui| {
        for (title, shortcut) in [
            (tr("Undo", "Geri al"), "Ctrl + Z"),
            (tr("Redo", "Yinele"), "Ctrl + Y"),
            (tr("Settings", "Ayarlar"), "Ctrl + ,"),
            (tr("Close", "Kapat"), "Esc"),
        ] {
            ui.weak(title);
            egui::Frame::new()
                .fill(theme().header)
                .stroke((1., theme().border))
                .inner_margin(egui::Margin::symmetric(6, 3))
                .corner_radius(4)
                .show(ui, |ui| {
                    ui.monospace(shortcut);
                });
            ui.add_space(3.);
        }
    });
}

// The two samples share the same Pine Ridge viewport. Only editor chrome changes.
fn theme_preview(ui: &Ui, r: Rect, art: Option<&TextureHandle>, high: bool) {
    let t = Theme::new(high);
    let p = ui.painter();
    p.rect_filled(r, 9, theme().header);
    let frame = Rect::from_min_max(r.min + vec2(7., 7.), r.right_bottom() - vec2(7., 38.));
    p.rect_filled(frame, 5, t.panel);
    let side = (frame.width() * 0.21).min(68.);
    let view = Rect::from_min_max(frame.min + vec2(side, 15.), frame.max - vec2(side, 0.));
    if let Some(tex) = art {
        let half = (view.height() / view.width() / 3.).min(0.165);
        egui::Image::new(tex)
            .uv(Rect::from_min_max(
                pos2(0., 5. / 6. - half),
                pos2(1., 5. / 6. + half),
            ))
            .paint_at(ui, view);
    }
    line(p, frame, view.top());
    icon(p, frame.left_top() + vec2(9., 8.), 9., Icon::Layers, CYAN);
    icon(p, frame.center_top() + vec2(0., 8.), 8., Icon::Play, CYAN);
    for i in 0..5 {
        let y = view.top() + 9. + i as f32 * 13.;
        let x = frame.left() + 6.;
        if i == 1 {
            p.rect_filled(
                Rect::from_min_size(pos2(x - 3., y - 5.), vec2(side - 6., 10.)),
                2,
                ACTIVE,
            );
        }
        p.circle_filled(pos2(x + 3., y), 2., if i == 1 { CYAN } else { t.mid });
        p.line_segment(
            [
                pos2(x + 9., y),
                pos2(x + side * (if i % 2 == 0 { 0.65 } else { 0.78 }), y),
            ],
            (2., if i == 1 { CYAN } else { t.dim }),
        );
        let field = Rect::from_min_size(pos2(view.right() + 5., y - 4.), vec2(side - 10., 8.));
        p.rect(field, 2, t.header, (1., t.border), StrokeKind::Inside);
        p.line_segment(
            [field.left_center() + vec2(3., 0.), field.center()],
            (1., t.mid),
        );
    }
}
