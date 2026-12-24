//! Reusable first-game walkthrough. The same page remains available after onboarding.
use super::*;

impl Panels {
    pub(super) fn guide(
        &mut self,
        ui: &mut Ui,
        model: &PanelModel<'_>,
        compact: bool,
        ready: bool,
    ) -> bool {
        if let Some(msg) = &model.home.notice {
            ui.colored_label(RED, crate::locale::feedback(msg));
            ui.add_space(8.);
        }
        let start = banner(ui, self.hub.artwork.as_ref(), compact, ready);
        let width = ui.available_width();
        let stacked = width < 620.;
        let gap = if compact { 22. } else { 36. };
        ui.add_space(gap);
        let steps_width = if stacked { width } else { (width - gap) * 0.54 };
        let tools_width = if stacked {
            width
        } else {
            width - steps_width - gap
        };
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.set_width(steps_width);
                steps(ui, compact, &model.assistant.settings.user);
            });
            ui.vertical(|ui| {
                ui.set_width(tools_width);
                ui.spacing_mut().item_spacing = vec2(7., if compact { 5. } else { 9. });
                Frame::new()
                    .fill(surface())
                    .stroke((1., edge()))
                    .inner_margin(if compact { 14 } else { 21 })
                    .corner_radius(14)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(tr("Optional tools", "İsteğe bağlı araçlar"))
                                .font(font(ui, 20.)),
                        );
                        if !compact {
                            ui.label(
                                RichText::new(tr(
                                    "You can also connect them later under Settings › Accounts.",
                                    "Daha sonra Ayarlar › Hesaplar bölümünden de bağlanabilirsiniz.",
                                ))
                                .color(theme().mid),
                            );
                        }
                        ui.add_space(if compact { 1. } else { 5. });
                        ui.spacing_mut().button_padding.x = 13.;
                        self.connections(ui, model);
                    });
            });
        });
        start
    }
}

fn banner(ui: &mut Ui, art: Option<&TextureHandle>, compact: bool, ready: bool) -> bool {
    let width = ui.available_width();
    let narrow = width < 820.;
    // Leave room for the complete walkthrough on short, wide displays.
    let space_below = if compact { 320. } else { 425. };
    let height = (width * 0.295)
        .min(ui.available_height() - space_below)
        .clamp(204., 320.);
    let r = illustrated_header(ui, art, Template::Course, height);
    let p = ui.painter();
    let left = r.left() + width * 0.036;
    let title_size = (width * 0.037).clamp(25., 40.);
    let copy_width = if width > 580. {
        width * 0.395
    } else {
        width * 0.9
    };
    let copy = p.layout(
        tr(
            "Make your first 3D game from the “Collect and finish” template. It works offline, without an account.",
            "“Topla ve bitir” şablonuyla ilk 3B oyununuzu yapın. Hesap açmadan çevrimdışı çalışabilirsiniz.",
        )
        .into(),
        FontId::proportional(if narrow { 14. } else { 16. }),
        theme().mid,
        copy_width,
    );
    let button_height = if compact { 38. } else { 44. };
    let gap = if compact { 10. } else { 15. };
    let top = r.center().y - (title_size + copy.size().y + gap * 3. + button_height) * 0.5;
    heading(
        ui,
        pos2(left, top + title_size / 2.),
        tr("Welcome to REngine", "REngine’e hoş geldiniz"),
        title_size,
    );
    let text = pos2(left, top + title_size + gap);
    let action = Rect::from_min_size(
        text + vec2(0., copy.size().y + 2. * gap),
        vec2(182., button_height),
    );
    p.galley(text, copy, theme().mid);
    button(
        ui,
        action,
        tr("Start with a course", "Parkurla başla"),
        Icon::Plus,
        true,
        ready,
    )
}

fn steps(ui: &mut Ui, compact: bool, settings: &crate::UserSettings) {
    ui.spacing_mut().item_spacing = vec2(0., 0.);
    ui.label(
        RichText::new(tr("First steps", "İlk adımlar"))
            .font(font(ui, if compact { 21. } else { 24. })),
    );
    let gap = if compact { 9. } else { 22. };
    let indent = if compact { 40. } else { 48. };
    let mut previous = None;
    for (i, (title, detail)) in [
        (
            tr("Create your project", "Projenizi oluşturun"),
            tr(
                "Name it, choose the number of coins and press “Create project”.",
                "Projeye ad verin, altın sayısını seçin ve “Proje oluştur” düğmesine basın.",
            ),
        ),
        (
            tr("Edit the scene", "Sahneyi düzenleyin"),
            tr(
                "Select a coin. Change its position and color in the panel on the right.",
                "Bir altın seçin. Sağdaki panelden konumunu ve rengini değiştirin.",
            ),
        ),
        (
            tr("Try the game", "Oyunu deneyin"),
            tr(
                "Press “Play”. Collect the coins with the arrow keys and reach the green gate.",
                "“Oynat” düğmesine basın. Yön tuşlarıyla altınları toplayın ve yeşil kapıya ulaşın.",
            ),
        ),
        (
            tr("Save and continue", "Kaydedin ve devam edin"),
            if settings.shortcuts {
                tr(
                    "Return to the editor with Esc and save with Ctrl+S. Open the project again from “My projects”.",
                    "Esc ile editöre dönün, Ctrl+S ile kaydedin. Projenizi “Projelerim” listesinden tekrar açabilirsiniz.",
                )
            } else {
                tr(
                    "Return to the editor with Esc and press “Save”. The project stays in “My projects”.",
                    "Esc ile editöre dönün ve “Kaydet” düğmesine basın. Projeniz “Projelerim” listesinde yer alır.",
                )
            },
        ),
    ].into_iter().enumerate() {
        ui.add_space(gap);
        let detail = ui.painter().layout(
            detail.into(),
            FontId::proportional(if compact { 14. } else { 15. }),
            theme().mid,
            ui.available_width() - indent,
        );
        let r = row(ui, 26. + detail.size().y);
        let p = ui.painter();
        let center = r.min + vec2(15., 12.);
        if let Some(y) = previous {
            p.vline(center.x, y..=center.y - 16., (1., theme().field));
        }
        previous = Some(center.y + 16.);
        p.circle_filled(center, 14., SELECTED);
        p.text(center, Align2::CENTER_CENTER, i + 1, font(ui, 15.), CYAN);
        heading(ui, r.min + vec2(indent, 11.), title, if compact { 16. } else { 18. });
        p.galley(r.min + vec2(indent, 26.), detail, theme().mid);
    }
}
