//! Where external programs appear outside their dialog: the guide, the header and a review.
use super::*;
use crate::{PanelModel, Panels, controls::*, panels::Dialog};
use egui::{Color32, FontId, Rect, StrokeKind, Ui, WidgetInfo, WidgetType, pos2, vec2};
use std::borrow::Cow;

/// Longest text of a program that is shown in one piece.
const QUOTE: usize = 160;

/// Programs with a connection or a setup, for the cards and menus that lead to the dialog.
pub(crate) fn summary(view: &View) -> Option<String> {
    let names = |pick: &dyn Fn(&Program) -> bool| {
        let names: Vec<_> = Agent::ALL
            .into_iter()
            .filter(|agent| pick(view.program(*agent)))
            .map(Agent::label)
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    if let Some(live) = names(&|program| program.live) {
        return Some(format!("{live} · {}", tr("Connected", "Bağlı")));
    }
    names(&|program| program.setup != Setup::None)
        .map(|ready| format!("{ready} · {}", tr("Set up", "Kurulu")))
}

/// Entry in the menu of the chat.
pub(crate) fn menu_label(view: &View) -> String {
    summary(view).unwrap_or_else(|| tr("AI programs · Setup", "YZ programları · Kurulum").into())
}

/// Name of the program behind the open review. Without it a person could take the change for
/// an answer of the chat in the editor.
pub(crate) fn origin(ui: &mut Ui, proposal: &Proposal) {
    let name = proposal.agent.label();
    let hint = tr(
        "{} prepared this from its own chat.",
        "Bunu {} kendi sohbetinden hazırladı.",
    )
    .replacen("{}", name, 1);
    let text = ui
        .painter()
        .layout_no_wrap(name.into(), FontId::proportional(14.), VIOLET);
    // One piece, so that the plug stays in front of the name in every layout direction.
    let size = vec2(text.size().x + 36., 24.);
    let (r, chip) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 6, PURPLE_FILL);
    icon(p, r.left_center() + vec2(15., 0.), 14., Icon::Plug, VIOLET);
    let at = r.left_center() + vec2(27., -text.size().y / 2.);
    p.galley(at, text, VIOLET);
    chip.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, hint.as_str()));
    chip.on_hover_text(hint);
}

/// The program above a review, together with its own words if it gave any.
pub(crate) fn headline(ui: &mut Ui, proposal: &Proposal) {
    origin(ui, proposal);
    let words = quote(&proposal.title);
    if !words.is_empty() {
        ui.label(words);
    }
}

/// The heading of a review with the words of the program behind it.
pub(crate) fn heading(review: &str, proposal: &Proposal) -> String {
    let words = quote(&proposal.title);
    if words.is_empty() {
        return review.to_owned();
    }
    format!("{review} · {words}")
}

/// What a review wants to change. The lines of a program have their own words.
pub(crate) fn changes<'a>(review: &'a crate::Review, view: &View) -> Cow<'a, str> {
    if view.proposal.is_some() {
        crate::locale::proposal_detail(&review.detail)
    } else {
        crate::locale::review_detail(&review.detail)
    }
}

/// Words of a program as one quoted line. Characters that could end the quote, turn the
/// reading direction or start a new line are replaced, so that the text cannot pass for a
/// message of REngine.
fn quote(text: &str) -> String {
    let mut clean = String::new();
    for c in text.chars() {
        let c = match c {
            '“' | '”' | '„' | '"' => '’',
            '\u{ad}'
            | '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}' => continue,
            c if c.is_control() || c.is_whitespace() => ' ',
            c => c,
        };
        if c != ' ' || !clean.ends_with(' ') {
            clean.push(c);
        }
    }
    let clean = clean.trim();
    if clean.is_empty() {
        return String::new();
    }
    if clean.chars().count() > QUOTE {
        let short: String = clean.chars().take(QUOTE - 1).collect();
        return format!("“{}…”", short.trim_end());
    }
    format!("“{clean}”")
}

impl View {
    /// Program that a person most likely wants to see when the dialog opens.
    pub(super) fn first(&self) -> Agent {
        let find = |pick: &dyn Fn(&Program) -> bool| {
            Agent::ALL
                .into_iter()
                .find(|agent| pick(self.program(*agent)))
        };
        self.proposal
            .as_ref()
            .map(|proposal| proposal.agent)
            .or_else(|| find(&|program| program.live))
            .or_else(|| find(&|program| program.setup != Setup::None))
            .or_else(|| find(&|program| program.found == Found::Yes))
            .unwrap_or(Agent::ClaudeCode)
    }
}

/// Width of the sign in the header without the name of the program.
const SIGN: f32 = 44.;

/// Name in the header while a program is connected or its preview waits.
fn sign_name(view: &View) -> Option<String> {
    let waiting = view.proposal.as_ref().map(|proposal| proposal.agent);
    let agent = waiting.or_else(|| view.live().next())?;
    Some(match view.live().count() {
        n @ 2.. if waiting.is_none() => format!("{} +{}", agent.label(), n - 1),
        _ => agent.label().to_owned(),
    })
}

/// Space that the sign with its name needs beside the next button. Nothing without a program.
pub(crate) fn sign_width(ui: &Ui, view: &View) -> f32 {
    let width = |name| {
        let font = FontId::proportional(13.);
        let text = ui.painter().layout_no_wrap(name, font, theme().text);
        text.size().x + 49. + 8.
    };
    sign_name(view).map_or(0., width)
}

impl Panels {
    /// Open the dialog. This only looks for the programs again. Nothing is switched on,
    /// written or allowed before the person asks for it there.
    pub(crate) fn open_connect(&mut self) {
        self.connect.chosen = None;
        self.connect.removing = None;
        self.connect.resume = false;
        self.connect.command.get_or_insert(Command::Search);
        self.dialog = Some(Dialog::Connect);
    }

    /// Go on where the person wanted to connect a program before a project was open.
    pub(crate) fn resume_connect(&mut self, model: &PanelModel<'_>) {
        if self.connect.resume
            && self.dialog.is_none()
            && !model.playing
            && model.assistant.review.is_none()
            && model.home.connect.folder.is_some()
        {
            self.open_connect();
        }
    }

    /// "Skip for now" in the guide. The connections stay available in the settings.
    pub(crate) fn skipped_connections(&mut self) -> bool {
        std::mem::take(&mut self.connect.skipped)
    }
    pub(crate) fn skip_connections(&mut self) {
        self.connect.skipped = true;
    }

    /// Show in the header that a program is connected or that its preview waits. `space`
    /// reaches from the mode switch to the next button.
    pub(crate) fn connect_badge(&mut self, ui: &Ui, space: Rect, model: &PanelModel<'_>) {
        let view = &model.home.connect;
        let waiting = view.proposal.as_ref().map(|proposal| proposal.agent);
        let live: Vec<_> = view.live().collect();
        let Some(agent) = waiting.or_else(|| live.first().copied()) else {
            return;
        };
        let name = sign_name(view).unwrap_or_default();
        let hint = if waiting.is_some() {
            tr(
                "{} prepared changes. Click to review them.",
                "{} değişiklik hazırladı. İncelemek için tıklayın.",
            )
            .replacen("{}", agent.label(), 1)
        } else {
            let names: Vec<_> = live.iter().map(|agent| agent.label()).collect();
            tr(
                "{} works in this project. Click for access and permissions.",
                "{} bu projede çalışıyor. Erişim ve izinler için tıklayın.",
            )
            .replacen("{}", &names.join(", "), 1)
        };
        let p = ui.painter();
        let text = p.layout_no_wrap(name, FontId::proportional(13.), theme().text);
        let wide = text.size().x + 49.;
        let w = if wide <= space.width() { wide } else { SIGN };
        if w > space.width() {
            return;
        }
        let r = Rect::from_min_max(pos2(space.right() - w, space.top()), space.max);
        let hit = click(ui, r, "external-programs").on_hover_text(&hint);
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), hint.as_str()));
        let hot = hit.hovered() || hit.has_focus();
        let (fill, edge): (Color32, Color32) = match (hot, waiting.is_some()) {
            (true, _) => (HOVER, CYAN),
            (_, true) => (PURPLE_FILL, VIOLET),
            _ => (theme().panel, theme().border),
        };
        p.rect(r, 6, fill, (1., edge), StrokeKind::Inside);
        let at = r.left_center();
        icon(p, at + vec2(16., 0.), 15., Icon::Plug, VIOLET);
        // A filled dot stands for a connection, a ring for a decision that is still open.
        let dot = at + vec2(31., 0.);
        if waiting.is_some() {
            p.circle_stroke(dot, 3.6, (1.6, VIOLET));
        } else {
            p.circle_filled(dot, 4., CYAN);
        }
        if w == wide {
            p.galley(at + vec2(40., -text.size().y / 2.), text, theme().text);
        }
        if hit.clicked() {
            if waiting.is_some() {
                self.dialog = Some(Dialog::Review);
            } else {
                self.open_connect();
            }
        }
    }
}
