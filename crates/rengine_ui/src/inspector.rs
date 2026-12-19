//! Direct manipulation of the selected primitive, expressed as edit intents.

use egui::{Align2, Color32, DragValue, FontId, Rect, ScrollArea, Ui, UiBuilder, vec2};
use glam::{EulerRot, Quat};
use rengine_core::{EntityUid, SceneEntity};

use crate::{
    controls::*,
    panels::{Action, PanelModel},
};

pub(crate) fn show(ui: &mut Ui, model: &PanelModel<'_>, out: &mut Vec<Action>) {
    let bar = row(ui, 48.);
    let c = bar.left_center() + vec2(21., 0.);
    icon(ui.painter(), c, 17., Icon::Tune, MID);
    label(ui.painter(), c + vec2(17., 0.), "Inspector", 15., TEXT);
    line(ui.painter(), bar, bar.bottom());
    let Some((id, entity)) = model
        .selected
        .and_then(|id| model.project.entities().get(&id).map(|e| (id, e)))
    else {
        ui.add_space(26.);
        ui.vertical_centered(|ui| {
            ui.weak("Select an object to inspect it.");
        });
        return;
    };
    let focus = Rect::from_center_size(bar.right_center() - vec2(28., 0.), vec2(30., 27.));
    if button(ui, focus, "focus", Icon::Focus, "", false)
        .on_hover_text("Frame selection (F)")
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
                Icon::Primitive(entity.shape),
                MINT,
            );
            let name = entity.name.rsplit(" / ").next().unwrap_or(&entity.name);
            let text = item.left_center() + vec2(50., -9.);
            label(ui.painter(), text, name, 15., TEXT);
            label(
                ui.painter(),
                text + vec2(0., 19.),
                type_name(entity.shape),
                12.,
                DIM,
            );
            line(ui.painter(), item, item.bottom());

            if model.playing {
                let r = row(ui, 30.);
                label(
                    ui.painter(),
                    r.left_center() + vec2(15., 0.),
                    "Authored values  /  Read only",
                    12.,
                    MINT,
                );
            }
            ui.add_enabled_ui(!model.playing, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                fields(ui, id, entity, out);
            });
            if !model.playing {
                let r = row(ui, 60.).shrink2(vec2(15., 0.));
                let b = Rect::from_center_size(r.center(), vec2(r.width(), 30.));
                let response = click(ui, b, "remove");
                if response.hovered() {
                    ui.painter().rect_filled(b, 5, HOVER);
                }
                icon(
                    ui.painter(),
                    b.left_center() + vec2(9., 0.),
                    16.,
                    Icon::Trash,
                    RED,
                );
                label(
                    ui.painter(),
                    b.left_center() + vec2(25., 0.),
                    "Delete object",
                    13.,
                    RED,
                );
                if response.clicked() {
                    out.push(Action::Delete(id));
                }
            }
        });
}

fn section(ui: &mut Ui, symbol: Icon, name: &str) {
    let header = row(ui, 46.);
    let c = header.left_center() + vec2(23., 0.);
    icon(ui.painter(), c, 16., symbol, MID);
    label(ui.painter(), c + vec2(17., 0.), name, 14.5, TEXT);
}

fn fields(ui: &mut Ui, id: EntityUid, entity: &SceneEntity, out: &mut Vec<Action>) {
    section(ui, Icon::Transform, "Transform");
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
    section(ui, Icon::Color, "Material");
    let material = row(ui, 29.).shrink2(vec2(15., 0.));
    let old = srgb(entity.color);
    let [red, green, blue, _] = old.to_array();
    let mut rgb = [red, green, blue];
    let mut picker =
        ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(material.min, vec2(41., 27.))));
    picker.spacing_mut().interact_size = vec2(39., 26.);
    if picker.color_edit_button_srgb(&mut rgb).changed() {
        out.push(Action::Color(id, rgb.map(|v| f32::from(v) / 255.)));
    }
    label(
        ui.painter(),
        material.left_center() + vec2(49., 0.),
        "Color",
        13.,
        MID,
    );
    ui.painter().text(
        material.right_center(),
        Align2::RIGHT_CENTER,
        format!("#{red:02X}{green:02X}{blue:02X}"),
        FontId::monospace(12.),
        MID,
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
        let response = click(ui, Rect::from_center_size(center, vec2(width, 23.)), value);
        let radius = (width / 2. - 3.).min(9.);
        ui.painter().circle_filled(center, radius, color);
        if color == old || response.hovered() {
            ui.painter().circle_stroke(center, radius + 2., (1., TEXT));
        }
        if response.clicked() {
            out.push(Action::Color(
                id,
                [red, green, blue].map(|v| f32::from(v) / 255.),
            ));
        }
    }
    line(ui.painter(), palette, palette.bottom());
}

fn axes(ui: &mut Ui, title: &str, unit: &str, values: &mut [f32; 3]) -> bool {
    let r = row(ui, 71.).shrink2(vec2(14., 0.));
    label(ui.painter(), r.left_top() + vec2(0., 10.), title, 13., MID);
    ui.painter().text(
        r.right_top() + vec2(0., 10.),
        Align2::RIGHT_CENTER,
        unit,
        FontId::proportional(12.),
        DIM,
    );
    let w = (r.width() - 10.) / 3.;
    let mut changed = false;
    for (i, (name, color)) in [
        ("X", RED),
        ("Y", MINT),
        ("Z", Color32::from_rgb(119, 172, 255)),
    ]
    .into_iter()
    .enumerate()
    {
        let cell = Rect::from_min_size(r.min + vec2((w + 5.) * i as f32, 26.), vec2(w, 29.));
        ui.painter().rect_filled(cell, 5, INSET);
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
        sub.style_mut().visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
        let (speed, range) = match title {
            "Rotation" => (0.5, -360.0..=360.0),
            "Scale" => (0.01, 0.001..=1000.0),
            _ => (0.025, -100_000.0..=100_000.0),
        };
        let resp = sub.add(
            DragValue::new(&mut values[i])
                .speed(speed)
                .range(range)
                .fixed_decimals(if title == "Rotation" { 1 } else { 2 })
                .update_while_editing(false),
        );
        changed |= resp
            .on_hover_text("Drag to adjust or click to enter a value")
            .changed();
    }
    changed
}
