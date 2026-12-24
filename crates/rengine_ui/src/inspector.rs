//! Direct manipulation of the selected primitive, expressed as edit intents.

use egui::{Align2, Color32, DragValue, FontId, Rect, ScrollArea, Ui, UiBuilder, vec2};
use glam::{EulerRot, Quat};
use rengine_core::{EntityUid, Gameplay, SceneEntity};

use crate::{
    controls::*,
    panels::{Action, Host, PanelModel},
};

pub(crate) fn show(ui: &mut Ui, model: &PanelModel<'_>, out: &mut Vec<Action>) {
    let bar = row(ui, 48.);
    let c = bar.left_center() + vec2(21., 0.);
    icon(ui.painter(), c, 17., Icon::Tune, CYAN);
    label(
        ui.painter(),
        c + vec2(17., 0.),
        tr("Inspector", "Özellikler"),
        15.,
        theme().text,
    );
    line(ui.painter(), bar, bar.bottom());
    let Some((id, entity)) = model
        .selected
        .and_then(|id| model.project.entities().get(&id).map(|e| (id, e)))
    else {
        ui.add_space(26.);
        ui.vertical_centered(|ui| {
            ui.weak(tr(
                "Select an object to inspect it.",
                "Özelliklerini görmek için bir nesne seçin.",
            ));
        });
        return;
    };
    let mut current;
    let entity = if let Some((_, pose)) = model.home.live_pose.filter(|(uid, _)| *uid == id) {
        current = entity.clone();
        current.transform = pose;
        &current
    } else {
        entity
    };
    let focus = Rect::from_center_size(bar.right_center() - vec2(28., 0.), vec2(30., 27.));
    if button(ui, focus, "focus", Icon::Focus, "", false)
        .on_hover_text(tr("Frame selection (F)", "Seçime odaklan (F)"))
        .clicked()
    {
        out.push(Action::Focus(id));
    }
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let item = row(ui, 74.).shrink2(vec2(15., 0.));
            let symbol = Rect::from_center_size(item.left_center() + vec2(19., 0.), vec2(38., 38.));
            ui.painter().rect_filled(symbol, 8, ACTIVE);
            icon(
                ui.painter(),
                symbol.center(),
                22.,
                object_icon(entity),
                CYAN,
            );
            let name = entity.name.rsplit(" / ").next().unwrap_or(&entity.name);
            let text = item.left_center() + vec2(50., -9.);
            label(ui.painter(), text, name, 15., theme().text);
            label(
                ui.painter(),
                text + vec2(0., 19.),
                role(entity),
                12.,
                theme().dim,
            );
            line(ui.painter(), item, item.bottom());

            if !model.home.extra.is_empty() {
                ui.label(format!(
                    "{} {} · {name}",
                    model.home.extra.len() + 1,
                    tr("selected, main object", "seçili, ana nesne")
                ));
            }
            if entity.components.hidden {
                ui.weak(tr("Hidden", "Gizli"));
            }
            if entity.components.locked {
                ui.weak(tr(
                    "Locked · Right-click the object to unlock it.",
                    "Kilitli · Sağ tık ile kilidi açın.",
                ));
            }
            if model.read_only() {
                let r = row(ui, 30.);
                label(
                    ui.painter(),
                    r.left_center() + vec2(15., 0.),
                    if model.playing {
                        tr("Stop Play to edit", "Düzenlemek için oyunu durdurun")
                    } else if model.home.room.view_only() {
                        tr("View only · Shared room", "Yalnızca izleme · Ortak oda")
                    } else {
                        tr("Preview · Read only", "Önizleme · Salt okunur")
                    },
                    12.,
                    CYAN,
                );
            }
            let key = ui.id().with(("filter", id));
            let mut query = ui
                .data_mut(|s| s.get_temp::<String>(key))
                .unwrap_or_default();
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(12, 0))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut query)
                            .margin(egui::Margin::symmetric(8, 5))
                            .desired_width(f32::INFINITY)
                            .hint_text(tr("Search properties", "Özellik ara")),
                    )
                });
            ui.data_mut(|s| s.insert_temp(key, query.clone()));
            let enabled = !model.read_only() && !entity.components.locked;
            ui.add_enabled_ui(enabled, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                if let rengine_core::Shape::Mesh(mesh) = entity.shape
                    && model.home.missing.contains(&mesh)
                {
                    ui.colored_label(
                        RED,
                        tr(
                            "This asset is missing or damaged. Restore its model file in the assets folder.",
                            "Varlık eksik veya bozuk. assets klasöründeki model dosyasını geri yükleyin.",
                        ),
                    );
                }
                if let Some(gameplay) = entity.gameplay {
                    egui::Frame::new()
                        .inner_margin(12)
                        .fill(theme().header)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 6.;
                            rules(ui, id, gameplay, out);
                        });
                }
            });
            fields(ui, id, entity, model, &query.to_lowercase(), out);
            if enabled {
                // Only the visible button deletes; the rest of the row is empty panel.
                let r = row(ui, 60.).shrink2(vec2(15., 15.));
                let title = tr("Delete object", "Nesneyi sil");
                let text =
                    ui.painter()
                        .layout_no_wrap(title.into(), FontId::proportional(13.), RED);
                let b = Rect::from_min_size(r.min, vec2(text.size().x + 42., r.height()));
                if button(ui, b, "remove", Icon::Trash, title, false).clicked() {
                    out.push(Action::Delete(id));
                }
            }
        });
}

/// Short description below the object name.
fn role(entity: &SceneEntity) -> &'static str {
    Host::of(&entity.components).map_or(type_name(entity.shape), |host| {
        tr(host.label(false), host.label(true))
    })
}

/// Explain the pickup game in the inspector of its objects.
fn rules(ui: &mut Ui, id: EntityUid, gameplay: Gameplay, out: &mut Vec<Action>) {
    match gameplay {
        Gameplay::Player => {
            ui.colored_label(
                CYAN,
                tr("Player · Follow camera", "Oyuncu · Takip kamerası"),
            );
            ui.label(tr(
                "Press Play. Collect the coins with WASD or the arrow keys, then reach the finish.",
                "Oynat’a basın. WASD veya ok tuşlarıyla altınları toplayın ve bitişe ulaşın.",
            ));
            ui.weak(tr(
                "Use Add a coin above the object list, then add a rule to the new coin.",
                "Yeni altın için nesne listesinin üstünden Toplanabilir ekle’yi seçin, ardından altına kural ekleyin.",
            ));
        }
        Gameplay::Finish => {
            ui.strong(tr("Finish rule", "Bitiş kuralı"));
            ui.label(tr(
                "The game ends when the player touches this with every active coin collected.",
                "Oyuncu dokunduğunda tüm etkin altınlar toplandıysa oyun biter.",
            ));
        }
        Gameplay::Collectible { points } => {
            ui.colored_label(
                CYAN,
                tr(
                    "Event   ›   Condition   ›   Action",
                    "Olay   ›   Koşul   ›   Eylem",
                ),
            );
            ui.label(tr(
                "Event    The player touches this coin",
                "Olay    Oyuncu bu altına değer",
            ));
            ui.label(tr(
                "Condition    Not collected yet",
                "Koşul    Henüz toplanmadı",
            ));
            ui.label(tr(
                "Action    Remove it and add to the score",
                "Eylem    Nesneyi kaldır ve skoru artır",
            ));
            if let Some(mut n) = points {
                ui.horizontal(|ui| {
                    ui.label(tr("Points", "Puan"));
                    if ui.add(DragValue::new(&mut n).range(1..=99)).changed() {
                        out.push(Action::Pickup(id, Some(n)));
                    }
                });
                if ui.button(tr("Remove the rule", "Kuralı kaldır")).clicked() {
                    out.push(Action::Pickup(id, None));
                }
            } else {
                ui.weak(tr(
                    "It gives no points until you add the rule.",
                    "Kural eklenene kadar puan vermez.",
                ));
                if crate::assistant::primary(ui, tr("Add the rule", "Kural ekle"), true) {
                    out.push(Action::Pickup(id, Some(1)));
                }
            }
        }
    }
}

fn fields(
    ui: &mut Ui,
    id: EntityUid,
    entity: &SceneEntity,
    model: &PanelModel<'_>,
    q: &str,
    out: &mut Vec<Action>,
) {
    let mut category =
        |title: &str, tags: &str, open: bool, body: &mut dyn FnMut(&mut Ui, &mut Vec<Action>)| {
            if q.is_empty() || format!("{title} {tags}").to_lowercase().contains(q) {
                let mut h = egui::CollapsingHeader::new(title)
                    .id_salt((id, title))
                    .default_open(open);
                if !q.is_empty() {
                    h = h.open(Some(true));
                }
                h.show(ui, |ui| {
                    ui.add_enabled_ui(!model.read_only() && !entity.components.locked, |ui| {
                        body(ui, out)
                    });
                });
            }
        };
    category(
        tr("Transform", "Dönüşüm"),
        "transform konum position rotation döndürme scale ölçek",
        true,
        &mut |ui, out| {
            let mut transform = entity.transform;
            let mut changed = axes(ui, "Position", "m", &mut transform.translation);
            let (x, y, z) = Quat::from_array(transform.rotation).to_euler(EulerRot::XYZ);
            let mut degrees = [x, y, z].map(f32::to_degrees);
            if axes(ui, "Rotation", "°", &mut degrees) {
                let [x, y, z] = degrees.map(f32::to_radians);
                transform.rotation = Quat::from_euler(EulerRot::XYZ, x, y, z)
                    .normalize()
                    .to_array();
                changed = true;
            }
            changed |= axes(ui, "Scale", "", &mut transform.scale);
            if changed {
                out.push(Action::Transform(id, transform));
            }
            let margin = row(ui, 9.).shrink2(vec2(15., 0.));
            line(ui.painter(), margin, margin.bottom());
            if ui
                .button(tr("Reset the transform", "Dönüşümü sıfırla"))
                .clicked()
            {
                out.push(Action::Transform(
                    id,
                    rengine_core::Transform {
                        translation: [0.; 3],
                        rotation: [0., 0., 0., 1.],
                        scale: [1.; 3],
                    },
                ));
            }
        },
    );
    // Color and texture have no effect without a shape.
    if !entity.components.marker() {
        category(
            tr("Material", "Malzeme"),
            "material color renk doku",
            true,
            &mut |ui, out| {
                let material = row(ui, 29.).shrink2(vec2(15., 0.));
                let old = srgb(entity.color);
                let [red, green, blue, _] = old.to_array();
                let mut rgb = [red, green, blue];
                let mut picker = ui.new_child(
                    UiBuilder::new().max_rect(Rect::from_min_size(material.min, vec2(41., 27.))),
                );
                picker.spacing_mut().interact_size = vec2(39., 26.);
                if picker.color_edit_button_srgb(&mut rgb).changed() {
                    out.push(Action::Color(id, rgb.map(|v| f32::from(v) / 255.)));
                }
                label(
                    ui.painter(),
                    material.left_center() + vec2(49., 0.),
                    tr("Color", "Renk"),
                    13.,
                    theme().mid,
                );
                ui.painter().text(
                    material.right_center(),
                    Align2::RIGHT_CENTER,
                    format!("#{red:02X}{green:02X}{blue:02X}"),
                    FontId::monospace(12.),
                    theme().mid,
                );
                let palette = row(ui, 53.).shrink2(vec2(15., 0.));
                let colors = [
                    0xf57062_u32,
                    0xf69e42,
                    0xf5d066,
                    0x88c77c,
                    0x43bfa5,
                    0x629def,
                    0xaf92ea,
                    0xe2e6ec,
                ];
                let width = palette.width() / colors.len() as f32;
                for (index, value) in colors.into_iter().enumerate() {
                    let [_, red, green, blue] = value.to_be_bytes();
                    let color = Color32::from_rgb(red, green, blue);
                    let center = palette.left_center() + vec2(width * (index as f32 + 0.5), 0.);
                    let response =
                        click(ui, Rect::from_center_size(center, vec2(width, 23.)), value);
                    let radius = (width / 2. - 3.).min(9.);
                    ui.painter().circle_filled(center, radius, color);
                    if color == old || response.hovered() {
                        ui.painter()
                            .circle_stroke(center, radius + 2., (1., theme().text));
                    }
                    if response.clicked() {
                        out.push(Action::Color(
                            id,
                            [red, green, blue].map(|v| f32::from(v) / 255.),
                        ));
                    }
                }
                line(ui.painter(), palette, palette.bottom());
                if ui.button(tr("Reset the color", "Rengi sıfırla")).clicked() {
                    out.push(Action::Color(id, [1.; 3]));
                }
                if entity.components.texture.is_some()
                    && ui
                        .button(tr("Remove the texture", "Dokuyu kaldır"))
                        .clicked()
                {
                    let mut d = entity.clone();
                    d.components.texture = None;
                    out.push(Action::Edit(id, d));
                }
            },
        );
    }
    let mut d = entity.clone();
    category(
        tr("Visibility", "Görünüm"),
        "visibility hide görünüm gizle",
        false,
        &mut |ui, out| {
            let mut hidden = entity.components.hidden;
            if crate::controls::tick(ui, &mut hidden, tr("Hide", "Gizle")).changed() {
                out.push(Action::Hide(id, hidden));
            }
        },
    );
    category(
        tr("Physics", "Fizik"),
        "physics collision trigger fizik çarpışma tetikleyici",
        false,
        &mut |ui, _| {
            let mut solid = model.project.is_solid(entity);
            if crate::controls::tick(ui, &mut solid, tr("Box collision", "Kutu çarpışması"))
                .changed()
            {
                d.components.collider = solid;
                d.components.walkable = !solid;
            }
            if ui
                .button(tr("Make it collectible", "Toplanabilir yap"))
                .clicked()
            {
                d.gameplay = Some(Gameplay::Collectible { points: Some(1) });
            }
        },
    );
    category(
        tr("Animation", "Animasyon"),
        "animation animasyon",
        false,
        &mut |ui, _| {
            ui.label(if matches!(d.shape, rengine_core::Shape::Mesh(_)) {
                tr(
                    "Press Play to see the motion of a rigged model.",
                    "İskeletli modelin hareketini görmek için Oynat’a basın.",
                )
            } else {
                tr(
                    "Press Play to try the behavior of the scene.",
                    "Sahnenin davranışını denemek için Oynat’a basın.",
                )
            });
        },
    );
    category(
        tr("Sound", "Ses"),
        "sound audio wav ses",
        d.components.sound.is_some(),
        &mut |ui, _| {
            if let Some(sound) = d.components.sound {
                ui.label(
                    model
                        .project
                        .resources()
                        .get(&sound)
                        .map_or(tr("The clip is missing", "Klip eksik"), |r| r.name.as_str()),
                );
                if ui.button(tr("Remove the sound", "Sesi kaldır")).clicked() {
                    d.components.sound = None;
                }
            } else {
                ui.weak(tr(
                    "Add a WAV clip to Project Files, then choose it here.",
                    "Proje dosyaları’na bir WAV klibi ekleyin, ardından buradan seçin.",
                ));
            }
            for (&key, r) in model.project.resources() {
                if r.kind == rengine_core::Kind::Audio
                    && ui
                        .selectable_label(d.components.sound == Some(key), &r.name)
                        .clicked()
                {
                    d.components.sound = Some(key);
                }
            }
        },
    );
    category(
        tr("Add a component", "Bileşen ekle"),
        "components bileşen ışık light kamera camera hud oyuncu player",
        true,
        &mut |ui, out| {
            crate::controls::tick(
                ui,
                &mut d.components.camera,
                tr("Camera at the start", "Başlangıç kamerası"),
            );
            crate::controls::tick(
                ui,
                &mut d.components.hud,
                tr("HUD · Show the object name", "HUD · Nesne adını göster"),
            );
            crate::controls::tick(ui, &mut d.components.light, tr("Sunlight", "Yönlü ışık"));
            if d.components.light {
                let mut l = model.project.lighting();
                let old = l;
                ui.add(egui::Slider::new(&mut l.illuminance_lux, 0.0..=150000.).text("lux"));
                ui.add(
                    egui::Slider::new(&mut l.azimuth_degrees, 0.0..=359.9)
                        .text(tr("Direction", "Yön")),
                );
                ui.add(
                    egui::Slider::new(&mut l.elevation_degrees, -90.0..=90.)
                        .text(tr("Height", "Yükseklik")),
                );
                if l != old {
                    out.push(Action::Sun(l));
                }
            }
            if ui.button(tr("Make it the player", "Oyuncu yap")).clicked() {
                d.gameplay = Some(Gameplay::Player);
            }
            if ui.button(tr("Make it the finish", "Bitiş yap")).clicked() {
                d.gameplay = Some(Gameplay::Finish);
            }
            if d.gameplay.is_some()
                && ui
                    .button(tr("Remove the game role", "Oyun görevini kaldır"))
                    .clicked()
            {
                d.gameplay = None;
            }
        },
    );
    if d != *entity {
        out.push(Action::Edit(id, d));
    }
}

fn axes(ui: &mut Ui, title: &str, unit: &str, values: &mut [f32; 3]) -> bool {
    let r = row(ui, 71.).shrink2(vec2(14., 0.));
    let caption = match title {
        "Position" => tr(title, "Konum"),
        "Rotation" => tr(title, "Döndürme"),
        "Scale" => tr(title, "Ölçek"),
        _ => title,
    };
    label(
        ui.painter(),
        r.left_top() + vec2(0., 10.),
        caption,
        13.,
        theme().mid,
    );
    ui.painter().text(
        r.right_top() + vec2(0., 10.),
        Align2::RIGHT_CENTER,
        unit,
        FontId::proportional(12.),
        theme().dim,
    );
    let w = (r.width() - 10.) / 3.;
    let mut changed = false;
    for (i, (name, color)) in [
        ("X", RED),
        ("Y", Color32::from_rgb(105, 230, 191)),
        ("Z", Color32::from_rgb(119, 172, 255)),
    ]
    .into_iter()
    .enumerate()
    {
        let cell = Rect::from_min_size(r.min + vec2((w + 5.) * i as f32, 26.), vec2(w, 29.));
        ui.painter().rect_filled(cell, 6, theme().inset);
        if crate::locale::high_contrast() {
            ui.painter()
                .rect_stroke(cell, 6, (1., theme().border), egui::StrokeKind::Outside);
        }
        label(
            ui.painter(),
            cell.left_center() + vec2(6., 0.),
            name,
            11.5,
            color,
        );
        let field = Rect::from_min_max(cell.min + vec2(17., 0.), cell.max);
        let mut sub = ui.new_child(UiBuilder::new().max_rect(field).id_salt((title, i)));
        sub.set_clip_rect(ui.clip_rect().intersect(field));
        sub.spacing_mut().button_padding = vec2(0., 5.);
        sub.spacing_mut().interact_size = field.size();
        let idle = &mut sub.style_mut().visuals.widgets.inactive;
        idle.bg_stroke = egui::Stroke::NONE;
        idle.weak_bg_fill = theme().inset;
        let (speed, range, places) = match title {
            "Rotation" => (0.5, -360.0..=360.0, 1),
            "Scale" => (0.01, 0.001..=1000.0, 2),
            _ => (0.025, -100_000.0..=100_000.0, 2),
        };
        let resp = sub.add(
            DragValue::new(&mut values[i])
                .speed(speed)
                .range(range)
                .fixed_decimals(places)
                .custom_formatter(|n, _| decimal(n, places))
                // Turkish keyboards type a comma as the decimal separator.
                .custom_parser(|s| {
                    let digits: String = s.split_whitespace().collect();
                    digits.replace(',', ".").replace('−', "-").parse().ok()
                })
                .update_while_editing(false),
        );
        changed |= resp
            .on_hover_text(tr(
                "Drag to adjust or click to enter a value",
                "Değiştirmek için sürükleyin veya değer girmek için tıklayın.",
            ))
            .changed();
    }
    changed
}
