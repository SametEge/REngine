//! Dialog for external AI programs: the switch, the programs and what one of them may do.
use super::*;
use crate::{
    PanelModel, Panels,
    assistant::{heading, primary},
    controls::*,
    locale::feedback,
    preferences::toggle,
};
use egui::{
    Align, Align2, Button, CollapsingHeader, ComboBox, FontId, Frame, Grid, Label, Layout, Margin,
    Painter, Pos2, Rect, RichText, ScrollArea, StrokeKind, TextStyle, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};
use rengine_ai::provider::profiles::{local, now};
use rengine_mcp::tools::Permission;

/// Below this width the programs are a menu above the details.
const STACKED: f32 = 600.;
/// Width of the list of programs next to the details.
const LIST: f32 = 224.;

/// Shape next to a state, so that the colour is never the only difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sign {
    Live,
    Set,
    Idle,
    Alert,
}

impl Sign {
    fn color(self) -> egui::Color32 {
        match self {
            Self::Live => CYAN,
            Self::Alert => RED,
            Self::Set | Self::Idle => theme().mid,
        }
    }
    fn draw(self, p: &Painter, at: Pos2) {
        match self {
            Self::Live => {
                p.circle_filled(at, 5., CYAN);
            }
            Self::Set => {
                p.circle_stroke(at, 4.5, (1.6, theme().text));
            }
            Self::Idle => {
                p.hline(at.x - 4.5..=at.x + 4.5, at.y, (1.6, theme().dim));
            }
            Self::Alert => {
                p.circle_filled(at, 7., RED);
                p.text(
                    at,
                    Align2::CENTER_CENTER,
                    "!",
                    FontId::proportional(11.),
                    INSET,
                );
            }
        }
    }
}

/// State of a program in a few words, the most important fact first.
pub(super) fn standing(program: &Program) -> (Sign, &'static str) {
    if program.busy {
        return (Sign::Idle, tr("Working…", "İşlem sürüyor…"));
    }
    if program.live {
        return (Sign::Live, tr("Connected", "Bağlı"));
    }
    if program.problem.is_some() {
        return (Sign::Alert, tr("Has a problem", "Sorun var"));
    }
    match (program.setup, program.allowed, program.found) {
        (Setup::Stale, ..) => (Sign::Alert, tr("Needs a repair", "Onarım gerekiyor")),
        (Setup::Done, None, _) => (Sign::Idle, tr("Set up · Not allowed", "Kurulu · İzin yok")),
        (Setup::Done, ..) => (
            Sign::Set,
            tr("Set up · Not connected", "Kurulu · Bağlı değil"),
        ),
        (Setup::None, _, Found::Yes) => {
            // Only the connection is missing. The program itself is there.
            (
                Sign::Idle,
                tr("Found · Not connected", "Bulundu · Bağlanmadı"),
            )
        }
        (Setup::None, _, Found::No) => (Sign::Idle, tr("Not found", "Bulunamadı")),
        (Setup::None, _, Found::Unknown) => (Sign::Idle, tr("Searching…", "Aranıyor…")),
    }
}

fn ago(at: i64, now: i64) -> String {
    let seconds = now.saturating_sub(at).max(0);
    if seconds < 60 {
        tr("just now", "az önce").into()
    } else if seconds < 3600 {
        format!("{} {}", seconds / 60, tr("min ago", "dk önce"))
    } else if seconds < 86400 {
        format!("{} {}", seconds / 3600, tr("h ago", "sa önce"))
    } else {
        // Date only. The local time with seconds stays in the tooltip.
        local(at).split(' ').next().unwrap_or_default().into()
    }
}

/// What a program asked for and did not get.
fn wish(what: What) -> &'static str {
    match what {
        What::Opened => tr("Wanted to open the project", "Projeyi açmak istedi"),
        What::Looked => tr("Wanted to read the scene", "Sahneyi okumak istedi"),
        What::Added => tr("Wanted to add a file", "Dosya eklemek istedi"),
        What::Proposed | What::Applied | What::Discarded => tr(
            "Wanted to change the scene",
            "Sahnede değişiklik yapmak istedi",
        ),
        What::Undone => tr(
            "Wanted to take back its last change",
            "Son değişikliğini geri almak istedi",
        ),
        What::Played => tr("Wanted to start Play", "Oyunu başlatmak istedi"),
        What::Stopped => tr("Wanted to stop Play", "Oyunu durdurmak istedi"),
        What::Tested => tr("Wanted to test the game", "Oyunu denemek istedi"),
        What::Checked => tr(
            "Wanted to look for problems before an export",
            "Dışa aktarma sorunlarını aramak istedi",
        ),
    }
}

/// One line of the activity list.
pub(super) fn sentence(event: &Event) -> String {
    let changes = |one: &'static str, many: &'static str| match event.count {
        1 => one.to_owned(),
        n => many.replacen("{}", &n.to_string(), 1),
    };
    // A sentence about something that was done would contradict the answer.
    if event.refused && event.what != What::Applied {
        let refused = tr("Refused", "Reddedildi");
        return format!("{} · {refused}", wish(event.what));
    }
    match event.what {
        What::Opened => tr("Opened the project", "Projeyi açtı").into(),
        What::Looked => tr("Read the scene", "Sahneyi okudu").into(),
        What::Added => tr("Added a file", "Dosya ekledi").into(),
        What::Proposed => changes(
            tr("Prepared one change", "Bir değişiklik hazırladı"),
            tr("Prepared {} changes", "{} değişiklik hazırladı"),
        ),
        // The person said yes, but the scene could not take the change.
        What::Applied if event.refused => changes(
            tr("Could not apply one change", "Bir değişiklik uygulanamadı"),
            tr("Could not apply {} changes", "{} değişiklik uygulanamadı"),
        ),
        What::Applied => changes(
            tr("You applied one change", "Bir değişikliği uyguladınız"),
            tr("You applied {} changes", "{} değişikliği uyguladınız"),
        ),
        What::Discarded => tr("The preview was discarded", "Önizlemeden vazgeçildi").into(),
        What::Undone => tr("Took back its last change", "Son değişikliğini geri aldı").into(),
        What::Played => tr("Started Play", "Oyunu başlattı").into(),
        What::Stopped => tr("Stopped Play", "Oyunu durdurdu").into(),
        What::Tested => tr("Tested the game", "Oyunu denedi").into(),
        What::Checked => tr(
            "Looked for problems before an export",
            "Dışa aktarma sorunlarını aradı",
        )
        .into(),
    }
}

fn title(ui: &mut Ui, logo: Option<&egui::TextureHandle>, width: f32) {
    let r = row(ui, 32.);
    let mut start = r.left_center();
    if width >= 300.
        && let Some(logo) = logo
    {
        ui.painter().image(
            logo.id(),
            Rect::from_center_size(start + vec2(15., 0.), vec2(30., 30.)),
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        start.x += 41.;
    }
    ui.painter().text(
        start,
        Align2::LEFT_CENTER,
        tr("AI programs", "YZ programları"),
        FontId::new(23., TextStyle::Heading.resolve(ui.style()).family),
        theme().text,
    );
    let close = Rect::from_center_size(r.right_center() - vec2(16., 0.), vec2(32., 32.));
    if button(ui, close, "dismiss", Icon::Close, "", false)
        .on_hover_text(tr("Close (Esc)", "Kapat (Esc)"))
        .clicked()
    {
        ui.close();
    }
}

fn quiet(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.5).color(theme().mid));
}

fn section(ui: &mut Ui, text: &str) {
    ui.add_space(7.);
    ui.label(RichText::new(text).strong().color(theme().text));
}

/// A sign and a text that may need more than one line.
fn state(ui: &mut Ui, sign: Sign, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 7.;
        let (r, _) = ui.allocate_exact_size(vec2(14., 18.), egui::Sense::hover());
        sign.draw(ui.painter(), r.center());
        ui.add(Label::new(RichText::new(text).size(14.).color(sign.color())).wrap());
    });
}

/// Where a step begins: its number and what to do.
fn step(ui: &mut Ui, number: usize, text: &str) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(20., 20.), egui::Sense::hover());
        let p = ui.painter();
        p.circle_filled(r.center(), 10., ACTIVE);
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            number,
            FontId::proportional(12.),
            CYAN,
        );
        ui.add(Label::new(text).wrap());
    });
}

fn programs(ui: &mut Ui, view: &View, current: Agent) -> Option<Agent> {
    let mut choice = None;
    ui.spacing_mut().item_spacing.y = 4.;
    for agent in Agent::ALL {
        let r = row(ui, 52.);
        let hit = click(ui, r, ("program", agent.id()));
        let (sign, text) = standing(view.program(agent));
        let selected = agent == current;
        let name = agent.label();
        hit.widget_info(|| {
            let title = format!("{name}, {text}");
            WidgetInfo::selected(
                WidgetType::SelectableLabel,
                ui.is_enabled(),
                selected,
                title,
            )
        });
        let p = ui.painter();
        if selected || hit.hovered() {
            p.rect_filled(r, 8, if selected { ACTIVE } else { HOVER });
        }
        if hit.has_focus() {
            p.rect_stroke(r, 8, (1.5, CYAN), StrokeKind::Inside);
        }
        sign.draw(p, r.left_center() + vec2(18., 0.));
        let at = r.left_center() + vec2(36., 0.);
        label(p, at - vec2(0., 10.), name, 15., theme().text);
        label(p, at + vec2(0., 10.), text, 13., sign.color());
        if hit.clicked() {
            choice = Some(agent);
        }
    }
    choice
}

impl Panels {
    pub(crate) fn connect_contents(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let view = &model.home.connect;
        let screen = ui.ctx().content_rect().size();
        let width = (screen.x - 68.).clamp(230., 800.);
        ui.set_width(width);
        ui.set_max_height(screen.y);
        crate::hub::typography(ui);
        for style in [TextStyle::Body, TextStyle::Button] {
            ui.style_mut()
                .text_styles
                .insert(style, FontId::proportional(15.));
        }
        ui.visuals_mut().weak_text_color = Some(theme().mid);
        ui.spacing_mut().button_padding = vec2(12., 6.);
        ui.spacing_mut().interact_size.y = 32.;
        ui.spacing_mut().item_spacing = vec2(9., 9.);
        ui.spacing_mut().scroll.dormant_handle_opacity = 0.65;
        let top = ui.cursor().top();
        title(ui, self.logo.as_ref(), width);
        // Room for the frame of the window and a margin around it.
        let rest = |ui: &Ui| screen.y - 78. - (ui.cursor().top() - top);
        let agent = self.connect.current(view);
        if view.folder.is_none() || width < STACKED || screen.y < 520. {
            ScrollArea::vertical()
                .id_salt("connect-page")
                .max_height(rest(ui).max(90.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width() - 10.);
                    intro(ui);
                    if view.folder.is_none() {
                        self.without_project(ui, model);
                        return;
                    }
                    self.connect.access(ui, view);
                    let (_, text) = standing(view.program(agent));
                    ComboBox::from_id_salt("connect-program")
                        .width(ui.available_width())
                        .selected_text(format!("{} · {text}", agent.label()))
                        .show_ui(ui, |ui| {
                            for next in Agent::ALL {
                                let (_, text) = standing(view.program(next));
                                let name = format!("{} · {text}", next.label());
                                if ui.selectable_label(next == agent, name).clicked() {
                                    self.connect.choose(next);
                                }
                            }
                        });
                    self.connect.details(ui, view, agent, true);
                });
            return;
        }
        intro(ui);
        self.connect.access(ui, view);
        ui.separator();
        let height = rest(ui).max(120.);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(LIST);
                if let Some(next) = programs(ui, view, agent) {
                    self.connect.choose(next);
                }
                ui.add_space(4.);
                if ui.button(tr("Search again", "Yeniden ara")).clicked() {
                    self.connect.command = Some(Command::Search);
                }
            });
            ui.add_space(6.);
            // A scroll area takes over the direction of its place, which is a row here.
            ui.vertical(|ui| {
                ScrollArea::vertical()
                    .id_salt(("connect-details", agent.id()))
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 10.);
                        // Never shorter than the list, so that small differences do not move the
                        // window.
                        ui.set_min_height(height.min(270.));
                        self.connect.details(ui, view, agent, false);
                    });
            });
        });
    }

    /// The setup belongs to a project. Show what is there and lead to a project.
    fn without_project(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let view = &model.home.connect;
        // A connection can still be open here, and it must be possible to end it.
        if view.access != Access::Off || view.trouble.is_some() {
            self.connect.access(ui, view);
        }
        section(ui, tr("On this computer", "Bu bilgisayarda"));
        for agent in Agent::ALL {
            let (sign, text) = match view.program(agent).found {
                Found::Yes => (Sign::Set, tr("Found", "Bulundu")),
                Found::No => (Sign::Idle, tr("Not found", "Bulunamadı")),
                Found::Unknown => (Sign::Idle, tr("Searching…", "Aranıyor…")),
            };
            state(ui, sign, &format!("{} · {text}", agent.label()));
        }
        ui.add_space(5.);
        ui.label(tr(
            "The skill and the permissions belong to one project. Open or create a project, then this window comes back by itself.",
            "Beceri ve izinler tek bir projeye aittir. Bir proje açın veya oluşturun, bu pencere kendiliğinden geri gelir.",
        ));
        let ready = !model.assistant.busy && model.assistant.review.is_none();
        ui.horizontal_wrapped(|ui| {
            let next = tr("Continue with a project", "Projeyle devam et");
            if primary(ui, next, ready) {
                self.connect.resume = true;
                self.choose_project(model.home);
                ui.close();
            }
            if ui.button(tr("Search again", "Yeniden ara")).clicked() {
                self.connect.command = Some(Command::Search);
            }
        });
        if !ready {
            quiet(
                ui,
                tr(
                    "Wait for the current task to finish.",
                    "Etkin işlemin bitmesini bekleyin.",
                ),
            );
        }
    }
}

fn intro(ui: &mut Ui) {
    ui.label(RichText::new(tr(
        "Keep your own chat in Claude Code, Codex, Cursor or Antigravity. The program reads the open scene and prepares changes, and you approve them here. No account or password is shared.",
        "Sohbetiniz Claude Code, Codex, Cursor veya Antigravity’de kalır. Program açık sahneyi okur ve değişiklik hazırlar, onayı burada siz verirsiniz. Hesap veya parola paylaşılmaz.",
    )).size(14.).color(theme().mid));
}

impl State {
    /// Keep the choice of the person. Until the search is complete the list still changes.
    fn current(&mut self, view: &View) -> Agent {
        if let Some(agent) = self.chosen {
            return agent;
        }
        let agent = view.first();
        if Agent::ALL
            .into_iter()
            .all(|agent| view.program(agent).found != Found::Unknown)
        {
            self.chosen = Some(agent);
        }
        agent
    }

    fn choose(&mut self, agent: Agent) {
        self.chosen = Some(agent);
        self.removing = None;
    }

    fn access(&mut self, ui: &mut Ui, view: &View) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            let mut on = view.access != Access::Off;
            let title = tr("Access for AI programs", "YZ programlarının erişimi");
            if toggle(ui, &mut on, title) {
                self.command = Some(Command::Enable(on));
            }
            let (sign, text) = match view.access {
                Access::Off => (
                    Sign::Idle,
                    tr(
                        "Off. No program can reach this editor.",
                        "Kapalı. Hiçbir program bu editöre ulaşamaz.",
                    ),
                ),
                Access::Opening => (
                    Sign::Idle,
                    tr("Opening the local connection…", "Yerel bağlantı açılıyor…"),
                ),
                Access::Ready => (
                    Sign::Live,
                    tr(
                        "On. Only programs on this computer that you allowed can connect.",
                        "Açık. Yalnızca bu bilgisayarda izin verdiğiniz programlar bağlanabilir.",
                    ),
                ),
                Access::Failed => (
                    Sign::Alert,
                    tr(
                        "The local connection could not be opened. Switch it off and on again.",
                        "Yerel bağlantı açılamadı. Kapatıp yeniden açın.",
                    ),
                ),
            };
            match &view.trouble {
                // The reason says the same as the general text, only more exactly.
                Some(reason) if view.access == Access::Failed => state(ui, sign, &feedback(reason)),
                Some(reason) => {
                    state(ui, sign, text);
                    state(ui, Sign::Alert, &feedback(reason));
                }
                None => state(ui, sign, text),
            }
        });
    }

    fn details(&mut self, ui: &mut Ui, view: &View, agent: Agent, stacked: bool) {
        let program = view.program(agent);
        let now = now();
        if !stacked {
            ui.label(heading(ui, agent.label(), 19.));
        }
        let (sign, text) = standing(program);
        let used = (program.used > 0).then(|| {
            let last = tr("Last request", "Son istek");
            format!("{text} · {last} {}", ago(program.used, now))
        });
        state(ui, sign, used.as_deref().unwrap_or(text));
        if program.used > 0 {
            // The shown age gets old when nothing else happens.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(30));
        }
        if let Some(text) = &program.problem {
            ui.colored_label(RED, feedback(text));
        }
        self.setup(ui, view, agent);
        if program.setup != Setup::None {
            self.steps(ui, view, agent);
        }
        if program.setup != Setup::None || program.allowed.is_some() {
            self.permissions(ui, program, agent);
        }
        recent(ui, view, agent, now);
        self.by_hand(ui, program);
    }

    /// The one thing to do next, and the way back.
    fn setup(&mut self, ui: &mut Ui, view: &View, agent: Agent) {
        let program = view.program(agent);
        let installed = program.setup != Setup::None;
        let free = !program.busy;
        if self.removing == Some(agent) && installed {
            ui.label(tr(
                "Remove the skill and the “rengine” entry from this project? Your own settings and the scene stay.",
                "Beceri ve “rengine” kaydı bu projeden kaldırılsın mı? Kendi ayarlarınız ve sahne kalır.",
            ));
            ui.horizontal_wrapped(|ui| {
                let remove = RichText::new(tr("Remove", "Kaldır")).color(RED);
                if ui.add_enabled(free, Button::new(remove)).clicked() {
                    self.command = Some(Command::Remove(agent));
                    self.removing = None;
                }
                if ui.button(tr("Cancel", "Vazgeç")).clicked() {
                    self.removing = None;
                }
            });
            return;
        }
        match (program.setup, program.found) {
            (Setup::None, Found::No) => quiet(
                ui,
                tr(
                    "Not found in the usual places. Install it from its own website and search again. If you keep it somewhere else, connect it anyway.",
                    "Bilinen konumlarda bulunamadı. Kendi sitesinden kurup yeniden arayın. Başka bir yerde duruyorsa yine de bağlayın.",
                ),
            ),
            (Setup::None, _) => quiet(
                ui,
                tr(
                    "Adds a skill and one “rengine” entry to this project and switches the access on. Your own settings stay as they are. A backup is saved first.",
                    "Bu projeye bir beceri ve tek bir “rengine” kaydı ekler, erişimi de açar. Kendi ayarlarınız değişmez. Önce yedek alınır.",
                ),
            ),
            (Setup::Stale, _) => quiet(
                ui,
                tr(
                    "A part of the setup is missing, was changed or belongs to another version of REngine. A repair keeps your own settings.",
                    "Kurulumun bir parçası eksik, değişmiş veya başka bir REngine sürümüne ait. Onarım kendi ayarlarınızı korur.",
                ),
            ),
            (Setup::Done, _) if program.allowed.is_none() => quiet(
                ui,
                tr(
                    "The setup is there, but you did not allow the program in this project. That happens when the files came with the project or were added by hand.",
                    "Kurulum hazır, ancak bu projede programa izin vermediniz. Dosyalar projeyle birlikte geldiğinde veya elle eklendiğinde böyle olur.",
                ),
            ),
            (Setup::Done, _) if view.access == Access::Off => quiet(
                ui,
                tr(
                    "The access is off. Switch it on above so that the program can connect.",
                    "Erişim kapalı. Programın bağlanabilmesi için yukarıdan açın.",
                ),
            ),
            (Setup::Done, _) => {}
        }
        ui.horizontal_wrapped(|ui| {
            match (program.setup, program.found) {
                (Setup::None, Found::No) => {
                    if primary(ui, tr("Search again", "Yeniden ara"), free) {
                        self.command = Some(Command::Search);
                    }
                    let anyway = Button::new(tr("Connect anyway", "Yine de bağla"));
                    if ui.add_enabled(free, anyway).clicked() {
                        self.command = Some(Command::Install(agent));
                    }
                }
                (Setup::None, _) => {
                    if primary(ui, tr("Connect", "Bağla"), free) {
                        self.command = Some(Command::Install(agent));
                    }
                }
                (Setup::Stale, _) => {
                    if primary(ui, tr("Repair", "Onar"), free) {
                        self.command = Some(Command::Install(agent));
                    }
                }
                (Setup::Done, _) => {
                    if program.allowed.is_none() && primary(ui, tr("Allow", "İzin ver"), free) {
                        self.command = Some(Command::Allow(agent, Permissions::reviewed()));
                    }
                }
            }
            if installed
                && ui
                    .add_enabled(free, Button::new(tr("Remove…", "Kaldır…")))
                    .clicked()
            {
                self.removing = Some(agent);
            }
            if program.busy {
                ui.spinner();
            }
        });
    }

    fn steps(&mut self, ui: &mut Ui, view: &View, agent: Agent) {
        section(ui, tr("Start working", "Çalışmaya başlayın"));
        let ask = tr(
            "Write what you want in its chat, for example:",
            "İstediğinizi programın sohbetine yazın, örneğin:",
        );
        if view.program(agent).live {
            ui.label(ask);
        } else {
            step(ui, 1, steps::open(agent));
            if let Some(folder) = &view.folder {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(tr("Open the folder", "Klasörü aç"))
                        .on_hover_text(steps::folder(folder))
                        .clicked()
                    {
                        self.command = Some(Command::Folder);
                    }
                });
                if let Some(line) = steps::command(agent, folder) {
                    self.copyable(ui, tr("Copy command", "Komutu kopyala"), &line);
                } else {
                    let path = steps::folder(folder);
                    self.copyable(ui, tr("Copy path", "Yolu kopyala"), &path);
                }
            }
            step(ui, 2, steps::trust(agent));
            step(ui, 3, ask);
        }
        self.copyable(ui, tr("Copy request", "İsteği kopyala"), steps::example());
        if view.access != Access::Off && view.program(agent).allowed.is_some() {
            quiet(
                ui,
                tr(
                    "If REngine is closed, the program opens it with this project.",
                    "REngine kapalıysa program onu bu projeyle açar.",
                ),
            );
        }
    }

    fn permissions(&mut self, ui: &mut Ui, program: &Program, agent: Agent) {
        section(
            ui,
            tr("Permissions in this project", "Bu projedeki izinler"),
        );
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let mut allowed = program.allowed.is_some();
            let title = tr("May work in this project", "Bu projede çalışabilir");
            if toggle(ui, &mut allowed, title) {
                self.command = Some(if allowed {
                    Command::Allow(agent, Permissions::reviewed())
                } else {
                    Command::Refuse(agent)
                });
            }
            quiet(
                ui,
                tr(
                    "Reads the scene, its objects and the list of files.",
                    "Sahneyi, nesneleri ve dosya listesini okur.",
                ),
            );
            let before = program.allowed.unwrap_or_default();
            let mut next = before;
            ui.add_enabled_ui(program.allowed.is_some(), |ui| {
                // A refused program tells the person the English name of the missing switch.
                let edit = tr(Permission::Edit.label(), "Değişiklik öner");
                toggle(ui, &mut next.edit, edit);
                quiet(
                    ui,
                    tr(
                        "Every change waits as a preview until you apply it.",
                        "Her değişiklik, siz uygulayana kadar önizleme olarak bekler.",
                    ),
                );
                let play = tr(Permission::Play.label(), "Oyunu başlat ve dene");
                toggle(ui, &mut next.play, play);
                let export = tr(Permission::Export.label(), "Dışa aktarmayı denetle");
                toggle(ui, &mut next.export, export);
            });
            if next != before && program.allowed.is_some() {
                self.command = Some(Command::Allow(agent, next));
            }
        });
        quiet(
            ui,
            tr(
                "REngine gives the program no command line, no other files, no passwords and no internet. What it may do on its own is set in the program itself.",
                "REngine programa komut satırı, başka dosyalar, parolalar veya internet erişimi vermez. Programın kendi başına neler yapabileceği kendi ayarlarında belirlenir.",
            ),
        );
    }

    /// The exact entry for people who edit the settings themselves, and the files behind it.
    fn by_hand(&mut self, ui: &mut Ui, program: &Program) {
        if program.manual.is_none() && program.files.is_empty() {
            return;
        }
        ui.add_space(7.);
        let title = RichText::new(tr("Files and setup by hand", "Dosyalar ve elle kurulum"));
        CollapsingHeader::new(title.strong())
            .id_salt("connect-by-hand")
            .show_unindented(ui, |ui| {
                if !program.files.is_empty() {
                    ui.label(if program.setup == Setup::None {
                        tr(
                            "“Connect” adds this to the project folder:",
                            "“Bağla” proje klasörüne şunları ekler:",
                        )
                    } else {
                        tr(
                            "This connection in the project folder:",
                            "Bu bağlantı proje klasöründe şunlardan oluşur:",
                        )
                    });
                    for file in &program.files {
                        ui.add(Label::new(RichText::new(file).monospace().size(13.)).wrap());
                    }
                }
                let Some(manual) = &program.manual else {
                    return;
                };
                ui.label(
                    tr(
                        "To add the entry yourself, write this into {}. If the file exists, add only the “rengine” part. Then search again, switch the access on and allow the program here.",
                        "Kaydı kendiniz eklemek için bunu {} dosyasına yazın. Dosya zaten varsa yalnızca “rengine” bölümünü ekleyin. Ardından yeniden arayın, erişimi açın ve programa burada izin verin.",
                    )
                    .replacen("{}", &manual.file, 1),
                );
                self.copyable(ui, tr("Copy entry", "Kaydı kopyala"), &manual.text);
            });
    }

    /// Text in a frame with a button that puts exactly this text on the clipboard.
    fn copyable(&mut self, ui: &mut Ui, action: &str, text: &str) {
        let id = ui.id().with(action);
        let time = ui.input(|i| i.time);
        let copied = self
            .copied
            .is_some_and(|(button, at)| button == id && time - at < 2.);
        let caption = if copied {
            tr("Copied", "Kopyalandı")
        } else {
            action
        };
        let body = Label::new(RichText::new(text).monospace().size(13.)).wrap();
        let mut clicked = false;
        Frame::new()
            .fill(theme().inset)
            .stroke((1., theme().border))
            .corner_radius(7)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let width = ui.available_width();
                ui.set_width(width);
                if width < 380. {
                    ui.add(body);
                    clicked = ui.button(caption).clicked();
                    return;
                }
                ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                    clicked = ui.button(caption).clicked();
                    ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(body);
                    });
                });
            });
        if clicked {
            ui.ctx().copy_text(text.to_owned());
            self.copied = Some((id, time));
        }
        if clicked || copied {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
}

fn recent(ui: &mut Ui, view: &View, agent: Agent, now: i64) {
    let mut events = view.recent.iter().filter(|event| event.agent == agent);
    let Some(first) = events.next() else {
        return;
    };
    section(ui, tr("Recent requests", "Son istekler"));
    Grid::new("connect-recent")
        .num_columns(2)
        .spacing(vec2(14., 4.))
        .min_row_height(20.)
        .show(ui, |ui| {
            for event in std::iter::once(first).chain(events.take(5)) {
                ui.label(
                    RichText::new(ago(event.at, now))
                        .size(13.5)
                        .color(theme().mid),
                )
                .on_hover_text(local(event.at));
                let color = if event.refused { RED } else { theme().text };
                ui.label(RichText::new(sentence(event)).size(14.).color(color));
                ui.end_row();
            }
        });
}
