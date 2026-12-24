//! Wording and pieces shared by the list, the details and the preview.

use std::{collections::BTreeSet, hash::Hash};

use egui::{
    Align, Color32, ComboBox, FontId, Frame, Label, Layout, Pos2, Rect, Response, RichText, Sense,
    StrokeKind, Ui, UiBuilder, WidgetInfo, WidgetType,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use rengine_skills::{
    LeftOut, Manifest, Origin, Package, Skill, Source, Tool, Warning, Why,
    diff::{Diff, Line},
};

use crate::controls::*;

/// Facts and hints. Body text of the window is 15.
pub(super) const SMALL: f32 = 13.;
const MONO: f32 = 13.;
const ROW: f32 = 18.;

/// What a permission lets the chat suggest.
pub(super) fn tool_label(tool: Tool) -> &'static str {
    match tool {
        Tool::Spawn => tr("Add objects", "Nesne ekleme"),
        Tool::Transform => tr(
            "Move, turn and scale objects",
            "Nesneleri taşıma, döndürme ve ölçekleme",
        ),
        Tool::Material => tr("Change colors", "Renkleri değiştirme"),
        Tool::Lighting => tr("Change the sun", "Güneşi değiştirme"),
        Tool::Delete => tr("Delete objects", "Nesne silme"),
        Tool::Meshy => tr(
            "Request Meshy models · Uses credits",
            "Meshy modeli isteme · Kredi harcar",
        ),
        Tool::Blender => tr(
            "Request Blender models · On this computer",
            "Blender modeli isteme · Bu bilgisayarda",
        ),
    }
}

/// Why the author should read on before deciding.
pub(super) fn warning_text(warning: Warning) -> &'static str {
    match warning {
        Warning::FolderName => tr(
            "The folder and the skill have different names.",
            "Klasörün ve becerinin adı farklı.",
        ),
        Warning::Commands => tr(
            "The text mentions commands or programs. REngine never runs them.",
            "Metinde komut veya programlardan söz ediliyor. REngine bunları çalıştırmaz.",
        ),
        Warning::Links => tr(
            "The text contains web addresses. REngine never opens them.",
            "Metinde web adresleri var. REngine bunları açmaz.",
        ),
        Warning::Secrets => tr(
            "The text mentions passwords or keys. Do not type any into the chat.",
            "Metinde parola veya anahtarlardan söz ediliyor. Bunları sohbete yazmayın.",
        ),
        Warning::Comments => tr(
            "The text has notes that other programs hide. Here you see all of them.",
            "Metinde başka programların göstermediği notlar var. Burada tümünü görürsünüz.",
        ),
        Warning::Override => tr(
            "The text may try to change the rules of the chat. Read it closely.",
            "Metin sohbetin kurallarını değiştirmeye çalışıyor olabilir. Dikkatle okuyun.",
        ),
    }
}

fn why_text(why: Why) -> &'static str {
    match why {
        Why::Missing => tr(
            "named in the text, but not there",
            "metinde geçiyor ama pakette yok",
        ),
        Why::Script => tr("program, never runs", "program, hiçbir zaman çalışmaz"),
        Why::Data => tr("not text", "metin değil"),
        Why::Long => tr("too long", "çok uzun"),
        Why::Outside => tr("outside the skill folder", "beceri klasörünün dışında"),
    }
}

/// Kind and name of the original. A recovered version has lost its name.
pub(super) fn source_text(source: &Source) -> String {
    let kind = match source.origin {
        Origin::File => tr("File", "Dosya"),
        Origin::Folder => tr("Folder", "Klasör"),
        Origin::Archive => "ZIP",
        Origin::Recovered => tr("Recovered", "Kurtarıldı"),
    };
    if source.name.is_empty() {
        kind.into()
    } else {
        format!("{kind} · {}", source.name)
    }
}

/// The author's label, or the start of the digest for a skill without one.
pub(super) fn version_text(label: Option<&str>, digest: &str) -> String {
    label.map_or_else(
        || digest.get(..7).unwrap_or(digest).to_owned(),
        ToOwned::to_owned,
    )
}

/// Whether a kept version came before the installed one. The newest is first in the list.
pub(super) fn older(skill: &Skill, digest: &str) -> bool {
    let place = |digest: &str| skill.versions.iter().position(|v| v.digest == digest);
    place(digest) > place(&skill.current)
}

/// Local calendar day of a stored moment.
pub(super) fn day(added: u64) -> String {
    let full = rengine_ai::provider::profiles::local(i64::try_from(added).unwrap_or_default());
    let date = full.split(' ').next().unwrap_or_default();
    match date.split('-').collect::<Vec<_>>()[..] {
        [year, month, day] => tr(date, &format!("{day}.{month}.{year}")).to_owned(),
        _ => full,
    }
}

/// Numbers grouped for reading: 1,240 or 1.240.
pub(super) fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(tr(",", "."));
        }
        out.push(c);
    }
    out
}

/// Lower case without Turkish marks, so that a search for "isik" finds "Işık".
pub(super) fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| *c != '\u{307}')
        .map(|c| match c {
            'ı' => 'i',
            'ş' => 's',
            'ğ' => 'g',
            'ü' => 'u',
            'ö' => 'o',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

pub(super) fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.);
    ui.label(RichText::new(title).strong().color(theme().text));
}

pub(super) fn small(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(RichText::new(text).size(SMALL).color(theme().mid))
}

/// Meaning of a message. The sign in front repeats what the color says.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Done,
    Note,
    Failed,
}

impl Tone {
    fn color(self) -> Color32 {
        match self {
            Self::Done => CYAN,
            Self::Note => VIOLET,
            Self::Failed => RED,
        }
    }
}

/// Outcome or obstacle at the top of the window.
pub(super) fn banner(ui: &mut Ui, text: &str, tone: Tone) {
    let color = tone.color();
    Frame::new()
        .fill(color.gamma_multiply(0.1))
        .stroke((1., color))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                sign(ui, tone);
                ui.add(Label::new(RichText::new(text).color(theme().text)).wrap());
            });
        });
}

/// Circle with a tick or an exclamation mark.
fn sign(ui: &mut Ui, tone: Tone) {
    let color = tone.color();
    let (r, _) = ui.allocate_exact_size(vec2(18., 20.), Sense::hover());
    let p = ui.painter();
    let c = r.center();
    p.circle_stroke(c, 8., (1.4, color));
    if tone != Tone::Done {
        p.line_segment([c - vec2(0., 4.2), c + vec2(0., 1.2)], (1.6, color));
        p.circle_filled(c + vec2(0., 4.), 1.1, color);
    } else {
        p.line(
            vec![c + vec2(-3.6, 0.2), c + vec2(-1., 3.), c + vec2(3.8, -2.8)],
            (1.6, color),
        );
    }
}

/// One line that ends with … where the room ends. Returns its width.
pub(super) fn clipped(ui: &Ui, at: Pos2, width: f32, text: &str, size: f32, color: Color32) -> f32 {
    clipped_in(ui, at, width, text, FontId::proportional(size), color)
}

pub(super) fn clipped_in(
    ui: &Ui,
    at: Pos2,
    width: f32,
    text: &str,
    font: FontId,
    color: Color32,
) -> f32 {
    let mut job = LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(1.));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let used = galley.size();
    ui.painter()
        .galley(at - vec2(0., used.y / 2.), galley, color);
    used.x
}

/// Area of a control that is painted by hand: pointer, keyboard focus and spoken name.
pub(super) fn target(
    ui: &Ui,
    r: Rect,
    id: impl Hash,
    info: impl Fn(bool) -> WidgetInfo,
) -> Response {
    let hit = click(ui, r, id);
    hit.widget_info(|| info(ui.is_enabled()));
    if hit.has_focus() {
        ui.painter()
            .rect_stroke(r, 8, (1.5, CYAN), StrokeKind::Inside);
    }
    hit
}

/// The switch of the settings window at a free place.
pub(super) fn paint_switch(ui: &Ui, center: Pos2, on: bool, hovered: bool) {
    let r = Rect::from_center_size(center, vec2(38., 22.));
    let p = ui.painter();
    p.rect_filled(r, 11, if on { CYAN } else { theme().field });
    let side = if on { 8. } else { -8. };
    let dark = on || crate::locale::high_contrast();
    p.circle_filled(
        center + vec2(side, 0.),
        if hovered { 8.5 } else { 7.5 },
        if dark { INSET } else { TEXT },
    );
}

pub(super) fn state_text(on: bool) -> &'static str {
    if on {
        tr("On", "Açık")
    } else {
        tr("Off", "Kapalı")
    }
}

/// Full-width switch. Returns true when it was used.
pub(super) fn switch_row(ui: &mut Ui, id: impl Hash, name: &str, on: bool) -> bool {
    let r = row(ui, 34.);
    let hit = target(ui, r, id, |enabled| {
        WidgetInfo::selected(WidgetType::Checkbox, enabled, on, name)
    });
    if hit.hovered() {
        ui.painter().rect_filled(r, 6, HOVER);
    }
    let state = state_text(on);
    let end = r.right_center() - vec2(27., 0.);
    paint_switch(ui, end, on, hit.hovered());
    let width = r.width() - 118.;
    clipped(
        ui,
        r.left_center() + vec2(8., 0.),
        width,
        name,
        15.,
        theme().text,
    );
    ui.painter().text(
        end - vec2(27., 0.),
        egui::Align2::RIGHT_CENTER,
        state,
        FontId::proportional(SMALL),
        theme().mid,
    );
    hit.clicked()
}

/// Arrow to the page before.
pub(super) fn back(ui: &Ui, r: Rect) -> bool {
    let name = tr("All skills", "Tüm beceriler");
    let hit = target(ui, r, "skills-back", |enabled| {
        WidgetInfo::labeled(WidgetType::Button, enabled, name)
    });
    let color = if hit.hovered() {
        ui.painter().rect_filled(r, 6, HOVER);
        theme().text
    } else {
        theme().mid
    };
    let c = r.center();
    ui.painter().line(
        vec![c + vec2(3., -6.), c - vec2(3., 0.), c + vec2(3., 6.)],
        (1.8, color),
    );
    hit.on_hover_text(name).clicked()
}

fn mark(ui: &Ui, center: Pos2, on: bool) {
    let p = ui.painter();
    if on {
        let points = [vec2(-4.5, 0.2), vec2(-1.4, 3.6), vec2(4.8, -3.6)];
        p.line(points.map(|v| center + v).to_vec(), (1.8, CYAN));
    } else {
        for x in [-1., 1.] {
            p.line_segment(
                [center - vec2(4., 4. * x), center + vec2(4., 4. * x)],
                (1.6, RED),
            );
        }
    }
}

/// One line with a tick or a cross in front of it.
fn marked(ui: &mut Ui, on: bool, text: &str, tag: Option<(&str, Color32)>) {
    ui.scope(|ui| {
        // Nothing here is a button, so the lines stand as close as those of the warnings.
        ui.spacing_mut().interact_size.y = 20.;
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18., 20.), Sense::hover());
            mark(ui, r.center(), on);
            ui.label(RichText::new(text).color(theme().text));
            if let Some((text, color)) = tag {
                ui.label(RichText::new(text).size(SMALL).strong().color(color));
            }
        });
    });
}

/// What the skill asks for, before the author has decided. `gained` is new in this version,
/// `denied` was switched off earlier and stays off.
pub(super) fn requests(
    ui: &mut Ui,
    manifest: &Manifest,
    gained: &BTreeSet<Tool>,
    denied: &BTreeSet<Tool>,
) {
    for tool in manifest.tools.iter().copied() {
        let off = denied.contains(&tool);
        let tag = if off {
            Some((tr("Stays off", "Kapalı kalır"), theme().dim))
        } else {
            gained.contains(&tool).then(|| (tr("New", "Yeni"), VIOLET))
        };
        marked(ui, !off, tool_label(tool), tag);
    }
    refused(ui, manifest);
}

/// Heading above the permissions of an installed skill and of an offer.
pub(super) fn promise(ui: &mut Ui) {
    section(ui, tr("What it may suggest", "Neler önerebilir"));
    small(
        ui,
        tr(
            "You review every suggestion before it changes anything.",
            "Her öneriyi uygulanmadan önce siz incelersiniz.",
        ),
    );
}

/// Requests that REngine does not fulfill, and where the basic permissions come from.
pub(super) fn refused(ui: &mut Ui, manifest: &Manifest) {
    if !manifest.blocked.is_empty() {
        let names = manifest.blocked.join(", ");
        let text = tr("REngine does not give: {}", "REngine vermez: {}").replacen("{}", &names, 1);
        marked(ui, false, &text, None);
    }
    if !manifest.explicit {
        small(
            ui,
            tr(
                "The skill names no editor tool, so it gets the four basic ones.",
                "Beceri bir editör aracı belirtmediği için dört temel aracı alır.",
            ),
        );
    }
}

pub(super) fn warnings(ui: &mut Ui, warnings: &[Warning]) {
    for &warning in warnings {
        let tone = if warning == Warning::Override {
            Tone::Failed
        } else {
            Tone::Note
        };
        ui.horizontal_top(|ui| {
            sign(ui, tone);
            ui.add(Label::new(RichText::new(warning_text(warning)).color(theme().text)).wrap());
        });
    }
}

/// Files that stay behind, with the reason for each.
pub(super) fn left_out(ui: &mut Ui, files: &[LeftOut]) {
    const SHOWN: usize = 12;
    for file in files.iter().take(SHOWN) {
        let text = format!("{}  ·  {}", file.path, why_text(file.why));
        small(ui, text);
    }
    if files.len() > SHOWN {
        small(
            ui,
            tr("and {} more", "ve {} dosya daha").replacen("{}", &count(files.len() - SHOWN), 1),
        );
    }
}

/// One value per line, with its name in front of it. Long values continue below.
pub(super) fn facts(ui: &mut Ui, facts: &[(&str, String)]) {
    const NAME: f32 = 92.;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 3.;
        for (name, value) in facts.iter().filter(|(_, value)| !value.is_empty()) {
            ui.horizontal_top(|ui| {
                let start = ui.cursor().left();
                ui.label(RichText::new(*name).size(SMALL).color(theme().dim));
                ui.add_space((start + NAME - ui.cursor().left()).max(0.));
                ui.add(Label::new(RichText::new(value).size(SMALL).color(theme().text)).wrap());
            });
        }
    });
}

/// Claims of the author of the skill. Nobody has checked them.
pub(super) fn claims(manifest: &Manifest) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(author) = &manifest.author {
        out.push((
            tr("Author", "Yazar"),
            tr("{} (not verified)", "{} (doğrulanmadı)").replacen("{}", author, 1),
        ));
    }
    if let Some(license) = &manifest.license {
        out.push((tr("License", "Lisans"), license.clone()));
    }
    if let Some(made) = &manifest.compatibility {
        out.push((tr("Made for", "Uyumluluk"), made.clone()));
    }
    out
}

/// Meaning of one row in a text view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mark {
    Plain,
    Added,
    Removed,
    /// Unchanged lines that are not listed.
    Gap,
    /// Name of a file.
    File,
}

/// Text in rows of equal height. Long lines wrap, so nothing hides beyond the edge, and
/// only the visible rows are laid out, so the length does not matter.
#[derive(Default)]
pub(super) struct Sheet {
    key: (String, usize, bool),
    pub(super) rows: Vec<(Mark, String)>,
}

/// Columns that a character needs. Wide scripts and symbols take two.
fn cells(c: char) -> usize {
    1 + usize::from(c as u32 >= 0x1100)
}

/// Split a line into pieces of at most `width` columns, at spaces where possible.
pub(super) fn wrap(line: &str, width: usize) -> Vec<&str> {
    let width = width.max(8);
    let mut out = Vec::new();
    let mut rest = line;
    loop {
        let (mut used, mut space, mut cut) = (0, None, None);
        for (at, c) in rest.char_indices() {
            used += cells(c);
            if used > width {
                cut = Some(space.unwrap_or(at));
                break;
            }
            if c == ' ' {
                space = Some(at + 1);
            }
        }
        let Some(cut) = cut else {
            out.push(rest);
            return out;
        };
        let (piece, tail) = rest.split_at(cut);
        out.push(piece);
        rest = tail;
    }
}

impl Sheet {
    fn push(&mut self, mark: Mark, line: &str, width: usize) {
        let line = line.replace('\t', "    ");
        self.rows.extend(
            wrap(&line, width)
                .into_iter()
                .map(|part| (mark, part.to_owned())),
        );
    }

    /// Rebuild the rows if they belong to another text, another width or another language.
    pub(super) fn show(&mut self, ui: &mut Ui, key: &str, fill: impl FnOnce(&mut Self, usize)) {
        Frame::new()
            .fill(theme().inset)
            .stroke((1., theme().border))
            .corner_radius(8)
            .inner_margin(10)
            .show(ui, |ui| {
                let font = FontId::monospace(MONO);
                let glyph = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'x')).max(1.);
                let width = (ui.available_width() / glyph).floor() as usize;
                let turkish = tr("", "tr") == "tr";
                if self.key.0 != key || self.key.1 != width || self.key.2 != turkish {
                    self.key = (key.to_owned(), width, turkish);
                    self.rows.clear();
                    fill(self, width);
                }
                self.paint(ui, &font);
            });
    }

    fn paint(&self, ui: &mut Ui, font: &FontId) {
        let height = ROW * self.rows.len() as f32;
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let clip = ui.clip_rect();
        let first = ((clip.top() - area.top()) / ROW).floor().max(0.) as usize;
        let last = ((clip.bottom() - area.top()) / ROW).ceil().max(0.) as usize;
        let last = last.min(self.rows.len());
        for (i, (mark, text)) in self.rows.iter().enumerate().take(last).skip(first) {
            let r =
                Rect::from_min_size(area.min + vec2(0., ROW * i as f32), vec2(area.width(), ROW));
            let (color, tint) = match mark {
                Mark::Plain => (theme().mid, None),
                Mark::Added => (theme().text, Some(CYAN)),
                Mark::Removed => (theme().text, Some(RED)),
                Mark::Gap => (theme().dim, None),
                Mark::File => (VIOLET, None),
            };
            if let Some(tint) = tint {
                ui.painter()
                    .rect_filled(r.expand2(vec2(4., 0.)), 0, tint.gamma_multiply(0.16));
            }
            let mut line = ui.new_child(
                UiBuilder::new()
                    .id_salt(i)
                    .max_rect(r)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            line.add(Label::new(RichText::new(text).font(font.clone()).color(color)).extend());
        }
    }
}

/// All texts of a package, one at a time, exactly as they are stored.
pub(super) fn texts(
    ui: &mut Ui,
    package: &Package,
    chosen: &mut Option<String>,
    sheet: &mut Sheet,
) {
    const MAIN: &str = "SKILL.md";
    let files = package.files();
    let path = chosen
        .as_deref()
        .filter(|path| files.contains_key(*path))
        .unwrap_or(MAIN)
        .to_owned();
    if files.len() > 1 {
        ComboBox::from_id_salt("skill-file")
            .width(ui.available_width().min(320.))
            .selected_text(&path)
            .show_ui(ui, |ui| {
                // The instructions come first, the other texts in path order.
                let others = files
                    .keys()
                    .map(String::as_str)
                    .filter(|name| *name != MAIN);
                for name in std::iter::once(MAIN).chain(others) {
                    if ui.selectable_label(name == path, name).clicked() {
                        *chosen = Some(name.to_owned());
                    }
                }
            });
    }
    let text = files.get(&path).map_or("", String::as_str);
    sheet.show(
        ui,
        &format!("{}/{path}", package.digest()),
        |sheet, width| {
            for line in text.lines() {
                sheet.push(Mark::Plain, line, width);
            }
        },
    );
}

/// Every changed line of an update. Unchanged parts are only counted.
pub(super) fn changes(ui: &mut Ui, key: &str, diff: &Diff, sheet: &mut Sheet) {
    sheet.show(ui, key, |sheet, width| {
        for (i, (path, lines)) in diff.lines.iter().enumerate() {
            if i > 0 {
                sheet.rows.push((Mark::Plain, String::new()));
            }
            let state = if diff.added.contains(path) {
                tr("  ·  new file", "  ·  yeni dosya")
            } else if diff.removed.contains(path) {
                tr("  ·  removed", "  ·  kaldırıldı")
            } else {
                ""
            };
            sheet.push(Mark::File, &format!("{path}{state}"), width);
            for line in lines {
                match line {
                    Line::Same(text) => sheet.push(Mark::Plain, &format!("  {text}"), width),
                    Line::Added(text) => sheet.push(Mark::Added, &format!("+ {text}"), width),
                    Line::Removed(text) => sheet.push(Mark::Removed, &format!("− {text}"), width),
                    Line::Gap(n) => sheet.push(
                        Mark::Gap,
                        &tr("  {} unchanged lines", "  {} satır aynı").replacen(
                            "{}",
                            &count(*n),
                            1,
                        ),
                        width,
                    ),
                }
            }
        }
    });
}

/// Lines that come and go, for the heading of the comparison.
pub(super) fn totals(diff: &Diff) -> (usize, usize) {
    let mut out = (0, 0);
    for line in diff.lines.iter().flat_map(|(_, lines)| lines) {
        match line {
            Line::Added(_) => out.0 += 1,
            Line::Removed(_) => out.1 += 1,
            Line::Same(_) | Line::Gap(_) => {}
        }
    }
    out
}
