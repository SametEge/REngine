//! Pages of the export window: choices with the checks, the text for a review, the progress and
//! the finished game.

use egui::{
    Align, Align2, Button, CollapsingHeader, Color32, FontId, Frame, Id, Layout, Margin,
    ProgressBar, Rect, RichText, ScrollArea, Sense, StrokeKind, TextEdit, TextStyle, Ui,
    WidgetInfo, WidgetType, pos2, vec2,
};
use rengine_export::{
    Area, ExportError, Finished, Issue, Level, Report, SelfTest, Settings, Step, Target, size,
    store_issues, trial::Outcome,
};

use super::{Advice, Command, Consent, Failure, Form, View, Work, receiver, request};
use crate::{
    PanelModel,
    assistant::{heading, primary},
    controls::*,
    locale,
};

/// Colour of a warning. Its symbol differs from the one of a blocker too.
const AMBER: Color32 = Color32::from_rgb(255, 217, 92);
const TARGETS: [Target; 3] = [Target::Friend, Target::Steam, Target::Epic];

/// Name and description of a target.
fn about(target: Target) -> (&'static str, &'static str) {
    match target {
        Target::Friend => (
            tr("Send to a friend", "Arkadaşına gönder"),
            tr(
                "One ZIP file with the game and everything it needs. Runs on Windows without an installation.",
                "Oyunu ve gereken her şeyi içeren tek ZIP dosyası. Windows’ta kurulum olmadan çalışır.",
            ),
        ),
        Target::Steam => (
            "Steam",
            tr(
                "A folder with the game, the SteamPipe scripts and instructions. You upload it yourself.",
                "Oyunu, SteamPipe betiklerini ve yönergeyi içeren klasör. Yüklemeyi siz yaparsınız.",
            ),
        ),
        Target::Epic => (
            "Epic Games Store",
            tr(
                "A folder with the game and instructions for the BuildPatch Tool. You upload it yourself.",
                "Oyunu ve BuildPatch Tool yönergesini içeren klasör. Yüklemeyi siz yaparsınız.",
            ),
        ),
    }
}

/// The main button below the choices, and what is missing for it.
struct Next {
    label: &'static str,
    /// Empty while something is missing.
    command: Option<Command>,
    hint: &'static str,
}

impl Next {
    fn of(settings: &Settings, results: Option<&Report>, model: &PanelModel<'_>) -> Self {
        let view = &model.home.export;
        let export = tr("Export", "Dışa aktar");
        let missing = |hint| Self {
            label: export,
            command: None,
            hint,
        };
        if !view.stored {
            return missing(tr(
                "This scene has no project folder. Create a project in the Project Center and build your game there.",
                "Bu sahnenin proje klasörü yok. Proje Merkezi’nde bir proje oluşturup oyununuzu orada hazırlayın.",
            ));
        }
        if view.work.is_some() {
            return missing(tr(
                "The checks are still running.",
                "Denetimler henüz bitmedi.",
            ));
        }
        if model.home.dirty {
            let busy = model.assistant.busy;
            return Self {
                label: tr("Save and check", "Kaydet ve denetle"),
                command: (!busy).then_some(Command::Check(true)),
                hint: if busy {
                    tr(
                        "Wait for the current AI request. Then the project can be saved.",
                        "Devam eden YZ isteğini bekleyin. Ardından proje kaydedilebilir.",
                    )
                } else {
                    tr(
                        "The export uses the saved project. Save your changes first.",
                        "Dışa aktarma, kayıtlı projeyi kullanır. Önce değişikliklerinizi kaydedin.",
                    )
                },
            };
        }
        let Some(report) = results else {
            return Self {
                label: tr("Check the project", "Projeyi denetle"),
                command: Some(Command::Check(false)),
                hint: tr(
                    "The project is checked before the export.",
                    "Dışa aktarmadan önce proje denetlenir.",
                ),
            };
        };
        let (fields, problems): (Vec<_>, Vec<_>) = report
            .of(Level::Blocker)
            .partition(|issue| issue.area() == Area::Store);
        if !problems.is_empty() {
            return missing(tr(
                "Fix the problems above, then check again.",
                "Yukarıdaki sorunları giderin, ardından yeniden denetleyin.",
            ));
        }
        if !fields.is_empty() {
            return missing(tr(
                "Fill in the marked fields first.",
                "Önce işaretli alanları doldurun.",
            ));
        }
        if settings.folder.as_os_str().is_empty() {
            return missing(tr(
                "Choose a folder for the finished game.",
                "Oyunun kaydedileceği klasörü seçin.",
            ));
        }
        Self {
            label: export,
            command: Some(Command::Start(Settings {
                instructions_turkish: model.assistant.settings.user.turkish,
                ..settings.clone()
            })),
            hint: "",
        }
    }
}

impl Form {
    pub(super) fn show(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let screen = ui.ctx().content_rect().size();
        ui.set_width((screen.x - 68.).clamp(230., 720.));
        // The window follows its content, not the size of the page before.
        ui.set_max_height(screen.y);
        crate::hub::typography(ui);
        ui.visuals_mut().weak_text_color = Some(theme().mid);
        ui.spacing_mut().button_padding = vec2(12., 6.);
        ui.spacing_mut().interact_size.y = 30.;
        ui.spacing_mut().item_spacing = vec2(9., 8.);
        ui.spacing_mut().scroll.dormant_handle_opacity = 0.65;
        let view = &model.home.export;
        let export = view.work.filter(|work| !work.checking);
        let settings = self.settings.get_or_insert_default();
        if let Some(work) = export {
            progress(ui, work, settings.target, &mut self.command);
        } else if let Some(Ok(game)) = &view.outcome {
            finished(ui, game, settings.target, &mut self.command);
        } else if self.question.is_some() {
            self.question(ui);
        } else {
            self.choices(ui, model);
        }
    }

    fn choices(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let view = &model.home.export;
        title(ui, tr("Export the game", "Oyunu dışa aktar"));
        let settings = self.settings.get_or_insert_default();
        let results = view.results(settings);
        let next = Next::of(settings, results.as_ref(), model);
        let failure = match &view.outcome {
            Some(Err(failure)) => Some(failure),
            _ => None,
        };
        let failed = failure.map(locale::failure).unwrap_or_default();
        let below = 42.
            + [failed.as_str(), next.hint]
                .map(|text| height(ui, text))
                .iter()
                .sum::<f32>();
        ScrollArea::vertical()
            .id_salt("export_choices")
            .max_height(space(ui, below))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 10.);
                targets(ui, &mut settings.target);
                ui.add_space(4.);
                details(ui, settings, view, &mut self.command);
                ui.separator();
                checks(ui, results.as_ref(), model, &mut self.command);
                ui.separator();
                let advised = advice(ui, results.is_some(), model, &mut self.command);
                if let (Some(receiver), Some(report)) = (advised, &results) {
                    let turkish = model.assistant.settings.user.turkish;
                    let text = request(report, settings, turkish);
                    self.question = Some(Consent { receiver, text });
                }
            });
        ui.separator();
        if let Some(failure) = failure {
            let (symbol, color) = match failure {
                Failure::Export(ExportError::Cancelled) => (Icon::Stop, theme().mid),
                _ => mark(Level::Blocker),
            };
            remark(ui, symbol, color, RichText::new(failed));
        }
        if !next.hint.is_empty() {
            ui.weak(next.hint);
        }
        footer(ui, |ui| {
            if primary(ui, next.label, next.command.is_some()) {
                self.command = next.command;
            }
        });
    }

    /// The whole text and its receiver, before anything leaves the computer.
    fn question(&mut self, ui: &mut Ui) {
        let Some(question) = self.question.clone() else {
            return;
        };
        title(
            ui,
            tr(
                "Send the results to the AI?",
                "Sonuçlar YZ’ye gönderilsin mi?",
            ),
        );
        let receiver = format!("{} {}", tr("Receiver:", "Alıcı:"), question.receiver);
        let explained = tr(
            "Nothing else about your game is sent, and it is sent only once. REngine adds just its fixed rules for a text answer. The text holds no file, key, folder or store number, and the answer changes nothing in your project. It can use credit or quota of this account.",
            "Oyununuz hakkında yalnızca bu metin, bir kez gönderilir. REngine buna yalnızca metin yanıtı için sabit kurallarını ekler. Metinde dosya, anahtar, klasör veya mağaza numarası yoktur ve yanıt projenizde hiçbir şeyi değiştirmez. Bu hesabın kredisi veya kotası kullanılabilir.",
        );
        let below = 42. + height(ui, &receiver) + height(ui, explained);
        ui.label(RichText::new(receiver).color(theme().text));
        ui.weak(explained);
        paper().show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("export_question")
                .max_height(space(ui, below) - 24.)
                .auto_shrink([false, true])
                .show(ui, |ui| ui.label(question.text.as_str()));
        });
        footer(ui, |ui| {
            if primary(ui, tr("Send once", "Bir kez gönder"), true) {
                self.command = Some(Command::Advise(question));
                self.question = None;
            }
            if ui.button(tr("Do not send", "Vazgeç")).clicked() {
                self.question = None;
            }
        });
    }
}

/// Three targets side by side, or one below the other in a narrow window.
fn targets(ui: &mut Ui, chosen: &mut Target) {
    const GAP: f32 = 8.;
    let whole = ui.available_width();
    let columns = if whole >= 560. { 3 } else { 1 };
    let width = (whole - GAP * (columns - 1) as f32) / columns as f32;
    let small = FontId::proportional(13.);
    let cards = TARGETS.map(|target| {
        let (name, text) = about(target);
        let text = ui
            .painter()
            .layout(text.into(), small.clone(), theme().mid, width - 48.);
        (target, name, text)
    });
    let highest = cards
        .iter()
        .map(|(.., text)| text.size().y)
        .fold(0., f32::max);
    let size = vec2(width, highest + 45.);
    let rows = TARGETS.len() / columns;
    let place = row(ui, size.y * rows as f32 + GAP * (rows - 1) as f32);
    for (n, (target, name, text)) in cards.into_iter().enumerate() {
        let step = vec2((n % columns) as f32, (n / columns) as f32);
        let r = Rect::from_min_size(place.min + step * (size + vec2(GAP, GAP)), size);
        let selected = *chosen == target;
        let response = click(ui, r, ("export_target", n));
        response
            .widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, name));
        let fill = match (selected, response.hovered()) {
            (true, _) => ACTIVE,
            (false, true) => HOVER,
            (false, false) => theme().inset,
        };
        let edge = if response.has_focus() {
            (2., CYAN)
        } else if selected {
            (1., CYAN)
        } else {
            (1., theme().border)
        };
        let p = ui.painter();
        p.rect(r, 8, fill, edge, StrokeKind::Inside);
        let dot = r.min + vec2(20., 22.);
        p.circle_stroke(dot, 7., (1.5, if selected { CYAN } else { theme().dim }));
        if selected {
            p.circle_filled(dot, 3.5, CYAN);
        }
        label(p, pos2(r.left() + 36., dot.y), name, 15., theme().text);
        p.galley(pos2(r.left() + 36., r.top() + 35.), text, theme().mid);
        if response.clicked() {
            *chosen = target;
        }
    }
}

/// Settings of the chosen target. A mistake stands below its field.
fn details(ui: &mut Ui, settings: &mut Settings, view: &View, command: &mut Option<Command>) {
    let issues = store_issues(settings);
    let found = |issue: &Issue| issues.iter().find(|found| *found == issue);
    match settings.target {
        Target::Friend => {}
        Target::Steam => {
            let (app, depot) = (&mut settings.steam_app, &mut settings.steam_depot);
            pair(
                ui,
                |ui| field(ui, "App ID", "1234560", app, 20, found(&Issue::SteamApp)),
                |ui| {
                    field(
                        ui,
                        "Depot ID",
                        "1234561",
                        depot,
                        20,
                        found(&Issue::SteamDepot),
                    )
                },
            );
        }
        Target::Epic => {
            let epic = &mut settings.epic;
            let optional = tr("Can follow later", "Sonra da girilebilir");
            let wrong = |name| found(&Issue::EpicId(name));
            let organization = (&mut epic.organization, "Organization ID");
            let product = (&mut epic.product, "Product ID");
            let artifact = (&mut epic.artifact, "Artifact ID");
            let client = (&mut epic.client, "Client ID");
            for [(first, a), (second, b)] in [[organization, product], [artifact, client]] {
                pair(
                    ui,
                    |ui| field(ui, a, optional, first, 200, wrong(a)),
                    |ui| field(ui, b, optional, second, 200, wrong(b)),
                );
            }
        }
    }
    for issue in issues
        .iter()
        .filter(|issue| issue.level() == Level::Warning)
    {
        let (symbol, color) = mark(Level::Warning);
        remark(ui, symbol, color, RichText::new(locale::issue(issue)));
    }
    let store = settings.target != Target::Friend;
    let (version, turkish) = (&mut settings.version, &mut settings.turkish);
    pair(
        ui,
        |ui| {
            caption(ui, tr("Language of the game menu", "Oyun menüsünün dili"));
            ui.horizontal(|ui| {
                crate::controls::pick(ui, turkish, false, "English");
                crate::controls::pick(ui, turkish, true, "Türkçe");
            });
        },
        |ui| {
            if store {
                let name = tr("Version", "Sürüm");
                field(ui, name, "1.0.0", version, 120, found(&Issue::Version));
            }
        },
    );
    let name = caption(
        ui,
        tr(
            "Folder for the finished game",
            "Oyunun kaydedileceği klasör",
        ),
    );
    let mut path = settings.folder.to_string_lossy().into_owned();
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 32.),
        Layout::right_to_left(Align::Center),
        |ui| {
            let choose = Button::new(tr("Choose folder…", "Klasör seç…"));
            if cfg!(windows) && ui.add_enabled(!view.browsing, choose).clicked() {
                *command = Some(Command::Browse(settings.folder.clone()));
            }
            let edit = input(&mut path, "Folder").hint_text(tr("Full path", "Tam yol"));
            let edited = ui.add_enabled(!view.browsing, edit).labelled_by(name);
            if edited.changed() {
                // Explorer copies a path in quotation marks.
                settings.folder = path.trim_matches('"').into();
            }
        },
    );
}

/// Two parts side by side, or one below the other in a narrow window.
fn pair(ui: &mut Ui, first: impl FnOnce(&mut Ui), second: impl FnOnce(&mut Ui)) {
    if ui.available_width() < 430. {
        first(ui);
        second(ui);
        return;
    }
    ui.columns(2, |columns| {
        if let [left, right] = columns {
            first(left);
            second(right);
        }
    });
}

fn caption(ui: &mut Ui, text: &str) -> Id {
    ui.label(RichText::new(text).size(13.).color(theme().mid))
        .id
}

fn input<'a>(value: &'a mut String, name: &str) -> TextEdit<'a> {
    TextEdit::singleline(value)
        .id(Id::new(("export_field", name)))
        .margin(Margin::symmetric(9, 7))
        .desired_width(f32::INFINITY)
}

fn field(
    ui: &mut Ui,
    name: &str,
    hint: &str,
    value: &mut String,
    limit: usize,
    issue: Option<&Issue>,
) {
    let caption = caption(ui, name);
    let empty = value.is_empty();
    ui.add(input(value, name).char_limit(limit).hint_text(hint))
        .labelled_by(caption);
    if let Some(issue) = issue {
        // An empty field is not a mistake yet, so it only gets the explanation.
        let color = if empty { theme().mid } else { RED };
        let text = locale::issue(issue);
        // A column stretches wrapped lines to its full width.
        ui.vertical(|ui| ui.label(RichText::new(text).size(13.).color(color)));
    }
}

/// Symbol and colour of a result.
fn mark(level: Level) -> (Icon, Color32) {
    match level {
        Level::Blocker => (Icon::Blocker, RED),
        Level::Warning => (Icon::Warning, AMBER),
        Level::Passed => (Icon::Check, CYAN),
    }
}

/// A symbol with a text that wraps beside it.
fn remark(ui: &mut Ui, symbol: Icon, color: Color32, text: RichText) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(16., 18.), Sense::hover());
        icon(ui.painter(), r.center(), 14., symbol, color);
        ui.vertical(|ui| ui.label(text));
    });
}

/// Heading and results of one level. Mistakes in a field already stand below it.
fn results(ui: &mut Ui, report: &Report, level: Level, heading: impl Fn(usize) -> String) {
    let issues: Vec<_> = report
        .of(level)
        .filter(|issue| level == Level::Passed || issue.area() != Area::Store)
        .collect();
    if issues.is_empty() {
        return;
    }
    let (symbol, color) = mark(level);
    let list = |ui: &mut Ui, text: Color32| {
        for issue in &issues {
            let line = RichText::new(locale::issue(issue)).color(text);
            remark(ui, symbol, color, line);
        }
    };
    let heading = RichText::new(heading(issues.len())).size(15.);
    if level == Level::Passed {
        CollapsingHeader::new(heading.color(theme().text))
            .id_salt("export_passed")
            .show(ui, |ui| list(ui, theme().mid));
    } else {
        ui.label(heading.color(color));
        list(ui, theme().text);
    }
}

fn warnings(ui: &mut Ui, report: &Report) {
    let stopped = report.of(Level::Blocker).next().is_some();
    results(ui, report, Level::Warning, |count| match count {
        // The problem above stops the export. A warning must not say the opposite.
        1 if stopped => tr("1 warning", "1 uyarı").into(),
        n if stopped => locale::counted(n, " warnings", " uyarı"),
        1 => tr(
            "1 warning. The game can still be exported.",
            "1 uyarı. Oyun yine de dışa aktarılabilir.",
        )
        .into(),
        n => locale::counted(
            n,
            " warnings. The game can still be exported.",
            " uyarı. Oyun yine de dışa aktarılabilir.",
        ),
    });
}

fn checks(
    ui: &mut Ui,
    report: Option<&Report>,
    model: &PanelModel<'_>,
    command: &mut Option<Command>,
) {
    let view = &model.home.export;
    let ready = view.stored && !model.home.dirty;
    ui.horizontal(|ui| {
        ui.label(heading(ui, tr("Checks", "Denetimler"), 16.));
        if ready && view.work.is_none() && report.is_some() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr("Check again", "Yeniden denetle")).clicked() {
                    *command = Some(Command::Check(false));
                }
            });
        }
    });
    if let Some(work) = view.work {
        bar(ui, work.share);
        ui.horizontal_wrapped(|ui| {
            stop(
                ui,
                work,
                tr("Cancel the checks", "Denetimleri iptal et"),
                command,
            );
            ui.weak(tr(
                "Looking for problems and playing the start scene once.",
                "Sorunlar aranıyor ve başlangıç sahnesi bir kez oynanıyor.",
            ));
        });
        return;
    }
    let Some(report) = report.filter(|_| ready) else {
        ui.weak(tr(
            "Start scene, files, links, a Play test, the program and private data are checked here.",
            "Başlangıç sahnesi, dosyalar, bağlantılar, oyun testi, program ve özel bilgiler burada denetlenir.",
        ));
        return;
    };
    results(ui, report, Level::Blocker, |count| match count {
        1 => tr(
            "1 problem stops the export.",
            "1 sorun dışa aktarmayı engelliyor.",
        )
        .into(),
        n => locale::counted(
            n,
            " problems stop the export.",
            " sorun dışa aktarmayı engelliyor.",
        ),
    });
    warnings(ui, report);
    results(ui, report, Level::Passed, |count| match count {
        1 => tr("1 check passed", "1 denetim tamam").into(),
        n => locale::counted(n, " checks passed", " denetim tamam"),
    });
}

/// Optional review. Returns the receiver when the author wants to see the text for it.
fn advice(
    ui: &mut Ui,
    checked: bool,
    model: &PanelModel<'_>,
    command: &mut Option<Command>,
) -> Option<String> {
    let view = &model.home.export;
    ui.label(heading(
        ui,
        tr("AI review (optional)", "YZ incelemesi (isteğe bağlı)"),
        16.,
    ));
    match &view.advice {
        Advice::Waiting(receiver) => {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(format!(
                    "{} {receiver}",
                    tr("Waiting for an answer from", "Yanıt bekleniyor:")
                ));
                if ui.button(tr("Stop waiting", "Beklemeyi bırak")).clicked() {
                    *command = Some(Command::Dismiss);
                }
            });
            return None;
        }
        Advice::Answer(receiver, text) => {
            ui.weak(format!(
                "{} {receiver}. {}",
                tr("Suggestions from", "Öneriler:"),
                tr("Nothing was changed.", "Hiçbir şey değiştirilmedi.")
            ));
            paper().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(text.as_str());
            });
            if ui
                .button(tr("Remove the answer", "Yanıtı kaldır"))
                .clicked()
            {
                *command = Some(Command::Dismiss);
            }
            return None;
        }
        Advice::Failed(reason) => {
            let (symbol, color) = mark(Level::Blocker);
            remark(ui, symbol, color, RichText::new(locale::feedback(reason)));
        }
        Advice::None => {}
    }
    let receiver = receiver(model.assistant);
    ui.weak(if receiver.is_some() {
        tr(
            "Your AI account can put these results in order and suggest what to do first. You read the whole text before it is sent. The export works without it.",
            "YZ hesabınız bu sonuçları önem sırasına koyup önce ne yapılacağını önerebilir. Metnin tamamını gönderilmeden önce okursunuz. Dışa aktarma bu olmadan da çalışır.",
        )
    } else {
        tr(
            "Connect an account under AI Account to get suggestions here. The export works without it.",
            "Burada öneri almak için YZ hesabı bölümünden bir hesap bağlayın. Dışa aktarma bu olmadan da çalışır.",
        )
    });
    let free = !model.assistant.busy && model.assistant.review.is_none();
    let ask = Button::new(tr(
        "Read the text for the AI…",
        "YZ’ye gidecek metni göster…",
    ));
    let enabled = checked && free && receiver.is_some() && view.work.is_none();
    let missing = if receiver.is_none() {
        tr("No AI account is connected.", "Bağlı bir YZ hesabı yok.")
    } else if !free {
        tr(
            "Wait for the current AI request.",
            "Devam eden YZ isteğini bekleyin.",
        )
    } else {
        tr("The checks must finish first.", "Önce denetimler bitmeli.")
    };
    let response = ui.add_enabled(enabled, ask);
    let clicked = response.clicked();
    response.on_disabled_hover_text(missing);
    receiver.filter(|_| clicked)
}

/// Steps of a running export.
fn progress(ui: &mut Ui, work: Work, target: Target, command: &mut Option<Command>) {
    title(ui, tr("Exporting the game", "Oyun dışa aktarılıyor"));
    let steps = [
        Step::Check,
        Step::Copy,
        Step::Test,
        Step::Pack,
        Step::Verify,
    ];
    // A store gets a folder, so nothing is packed.
    let steps = steps
        .into_iter()
        .filter(|step| target == Target::Friend || *step != Step::Pack);
    let mut done = true;
    for step in steps {
        let current = step == work.step;
        done &= !current;
        let (symbol, color, text) = match (current, done) {
            (true, _) => (Icon::Right, VIOLET, theme().text),
            (false, true) => (Icon::Check, CYAN, theme().mid),
            (false, false) => (Icon::Later, theme().dim, theme().dim),
        };
        let line = RichText::new(locale::step(step)).color(text);
        remark(ui, symbol, color, line);
    }
    bar(ui, work.share);
    ui.weak(tr(
        "The finished game plays itself once without opening a window. This can take a few minutes. Your project does not change.",
        "Hazırlanan oyun, pencere açmadan kendini bir kez dener. Bu birkaç dakika sürebilir. Projeniz değişmez.",
    ));
    footer(ui, |ui| {
        stop(
            ui,
            work,
            tr("Cancel the export", "Dışa aktarmayı iptal et"),
            command,
        );
    });
}

fn stop(ui: &mut Ui, work: Work, name: &str, command: &mut Option<Command>) {
    let name = if work.stopping {
        tr("Stopping…", "Durduruluyor…")
    } else {
        name
    };
    if ui.add_enabled(!work.stopping, Button::new(name)).clicked() {
        *command = Some(Command::Cancel);
    }
}

fn bar(ui: &mut Ui, share: f32) {
    let percent = (share.clamp(0., 1.) * 100.).round();
    // Turkish puts the sign in front of the number.
    let text = format!("{}{percent}{}", tr("", "%"), tr("%", ""));
    let width = (ui.available_width() - 52.).max(40.);
    ui.horizontal(|ui| {
        ui.add(
            ProgressBar::new(share)
                .desired_width(width)
                .desired_height(8.)
                .fill(CYAN),
        );
        ui.label(text);
    });
}

fn finished(ui: &mut Ui, game: &Finished, target: Target, command: &mut Option<Command>) {
    title(ui, tr("The game is ready", "Oyun hazır"));
    ScrollArea::vertical()
        .id_salt("export_finished")
        .max_height(space(ui, 42.))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(ui.available_width() - 10.);
            let name = game.path.file_name().unwrap_or(game.path.as_os_str());
            let (symbol, color) = mark(Level::Passed);
            let line = format!("{} · {}", name.to_string_lossy(), size(game.bytes));
            let line = heading(ui, &line, 16.);
            remark(ui, symbol, color, line);
            ui.weak(game.path.display().to_string());
            ui.label(tested(&game.test));
            ui.separator();
            ui.label(heading(ui, tr("What comes next", "Sırada ne var?"), 16.));
            ui.label(match target {
                Target::Friend => tr(
                    "Send this ZIP file to your friend. Your friend extracts all of it into a folder and starts the game there. It needs no installation, account or connection.",
                    "Bu ZIP dosyasını arkadaşınıza gönderin. Arkadaşınız tamamını bir klasöre çıkarıp oyunu oradan başlatır. Kurulum, hesap veya bağlantı gerekmez.",
                ),
                Target::Steam => tr(
                    "Nothing was uploaded. The text file in this folder explains step by step how you upload the game with SteamPipe and your own Steamworks account.",
                    "Hiçbir şey yüklenmedi. Klasördeki metin dosyası, oyunu SteamPipe ve kendi Steamworks hesabınızla nasıl yükleyeceğinizi adım adım anlatır.",
                ),
                Target::Epic => tr(
                    "Nothing was uploaded. The text file in this folder explains step by step how you upload the game with the BuildPatch Tool and your own Epic account.",
                    "Hiçbir şey yüklenmedi. Klasördeki metin dosyası, oyunu BuildPatch Tool ve kendi Epic hesabınızla nasıl yükleyeceğinizi adım adım anlatır.",
                ),
            });
            if game.report.of(Level::Warning).next().is_some() {
                ui.separator();
                ui.label(heading(ui, tr("Good to know", "Bilmenizde fayda var"), 16.));
                for issue in game.report.of(Level::Warning) {
                    let (symbol, color) = mark(Level::Warning);
                    remark(ui, symbol, color, RichText::new(locale::issue(issue)));
                }
            }
        });
    ui.separator();
    footer(ui, |ui| {
        if primary(ui, tr("Show in folder", "Klasörde göster"), true) {
            *command = Some(Command::Reveal);
        }
        if ui
            .button(tr("Back to the choices", "Seçimlere dön"))
            .clicked()
        {
            *command = Some(Command::Again);
        }
    });
}

/// What the finished game found out about itself.
fn tested(test: &SelfTest) -> String {
    let start = tr(
        "The finished game was started and tested on this computer.",
        "Hazırlanan oyun bu bilgisayarda çalıştırıldı ve denendi.",
    );
    let won = test
        .trial
        .as_ref()
        .filter(|trial| trial.outcome == Outcome::Finished)
        .map(|trial| Issue::Finished(trial.score, trial.goal, trial.seconds))
        .map(|issue| format!(" {}", locale::issue(&issue)))
        .unwrap_or_default();
    let content = [
        (tr("Objects", "Nesne"), test.objects),
        (tr("models", "model"), test.models),
        (tr("textures", "doku"), test.textures),
        (tr("sounds", "ses"), test.sounds),
    ]
    .map(|(name, count)| format!("{name}: {count}"))
    .join(" · ");
    format!("{start}{won} {content}")
}

/// Title and close button of every page.
fn title(ui: &mut Ui, text: &str) {
    let r = row(ui, 32.);
    let family = TextStyle::Heading.resolve(ui.style()).family;
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        text,
        FontId::new(21., family),
        theme().text,
    );
    let place = Rect::from_center_size(r.right_center() - vec2(16., 0.), vec2(32., 32.));
    let name = tr("Close (Esc)", "Kapat (Esc)");
    let response = button(ui, place, "dismiss", Icon::Close, "", false).on_hover_text(name);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    if response.clicked() {
        ui.close();
    }
}

/// Buttons at the right end of the last row, the main one first.
fn footer(ui: &mut Ui, buttons: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), 34.);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), buttons);
}

fn paper() -> Frame {
    Frame::new()
        .fill(theme().inset)
        .stroke((1., theme().border))
        .corner_radius(8)
        .inner_margin(12)
}

/// Height of a text below the scrolling part.
fn height(ui: &Ui, text: &str) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let width = ui.available_width() - 25.;
    let font = TextStyle::Body.resolve(ui.style());
    let text = ui.painter().layout(text.into(), font, theme().text, width);
    text.size().y + ui.spacing().item_spacing.y
}

/// Height that is left for the scrolling part between the title and the last rows.
fn space(ui: &Ui, below: f32) -> f32 {
    // Margins of the window and some space around it, title and separator.
    (ui.ctx().content_rect().height() - 44. - 24. - 50. - below).clamp(72., 620.)
}
