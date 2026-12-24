//! What a person sees and controls. Nothing here needs a window or a GPU.

use std::{collections::BTreeSet, time::Duration};

use egui::{
    Align, Align2, Color32, Context, Event, FontId, FullOutput, Key, PointerButton, Pos2, RawInput,
    Rect, Sense, Stroke, StrokeKind, TextureId, Ui, pos2, vec2,
};
use glam::{Vec2, Vec3};
use rengine_core::Shape;
use rengine_game::{
    Game, Playback, SimulationError, View, course::Round, package::Package, sounds, source,
};
use rengine_render::Instance;

use crate::text::Words;

const ACCENT: Color32 = Color32::from_rgb(99, 229, 255);
const TEXT: Color32 = Color32::from_rgb(236, 242, 255);
const MUTED: Color32 = Color32::from_rgb(180, 193, 220);
const PANEL: Color32 = Color32::from_rgb(14, 20, 35);
const BUTTON: Color32 = Color32::from_rgb(28, 39, 62);
const HOVER: Color32 = Color32::from_rgb(24, 61, 89);
/// How long the keys are explained at the start, in seconds of play.
const HINT: f32 = 9.;

/// What happens on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The rules run and the keys belong to the player.
    Playing,
    /// The menu is open and everything stands still.
    Paused,
    /// The round is won.
    Won,
}

/// Choice in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Resume,
    Restart,
    Fullscreen,
    Sound,
    Quit,
}

/// Input for the rules, collected while the picture is laid out.
#[derive(Default)]
struct Controls {
    direction: Vec3,
    run: bool,
    jump: bool,
    orbit: Vec2,
    zoom: f32,
    destination: Option<Vec3>,
}

/// One running game with its menu.
pub struct Screen {
    package: Package,
    game: Game,
    view: View,
    mode: Mode,
    sound: Option<Playback>,
    muted: bool,
    /// The sounds begin together with the first picture.
    silent: bool,
    /// Keys that are down, to tell a held key from a new press.
    held: BTreeSet<Key>,
    /// Another window received the end of every held mouse button.
    released: bool,
    /// Seconds of play in this attempt.
    played: f32,
    /// The menu has just opened, so its first entry takes the keyboard.
    opened: bool,
    /// The program should end.
    pub quit: bool,
    /// The window should fill the screen.
    pub fullscreen: bool,
}

/// Take a key out of the input and tell whether it was pressed anew.
fn take(raw: &mut RawInput, wanted: Key, alt: bool) -> bool {
    let mut pressed = false;
    raw.events.retain(|event| match event {
        Event::Key {
            key,
            pressed: down,
            repeat,
            modifiers,
            ..
        } if *key == wanted && modifiers.alt == alt => {
            pressed |= *down && !*repeat;
            false
        }
        _ => true,
    });
    pressed
}

/// Let go of all mouse buttons. The pointer moves away first, so that this is no click.
fn release_buttons(ctx: &Context, raw: &mut RawInput) {
    use PointerButton::{Extra1, Extra2, Middle, Primary, Secondary};
    let away = pos2(-1e5, -1e5);
    let mut events = vec![Event::PointerMoved(away)];
    ctx.input(|i| {
        let all = [Primary, Secondary, Middle, Extra1, Extra2].into_iter();
        let down = all.filter(|button| i.pointer.button_down(*button));
        events.extend(down.map(|button| Event::PointerButton {
            pos: away,
            button,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }));
    });
    if events.len() > 1 {
        events.push(Event::PointerGone);
        raw.events.splice(0..0, events);
    }
}

impl Screen {
    /// Start a game from its first moment.
    pub fn new(package: Package) -> Result<Self, SimulationError> {
        let game = package.start()?;
        Ok(Self {
            view: game.start_view().unwrap_or_default(),
            game,
            package,
            mode: Mode::Playing,
            sound: None,
            muted: false,
            silent: true,
            held: BTreeSet::new(),
            released: false,
            played: 0.,
            opened: false,
            quit: false,
            fullscreen: false,
        })
    }

    /// Name of the game.
    pub fn title(&self) -> &str {
        &self.package.title
    }

    /// Whether the picture changes without input.
    pub fn moving(&self) -> bool {
        self.mode == Mode::Playing
    }

    /// Camera of this picture.
    pub fn view(&self) -> &View {
        &self.view
    }

    /// The running rules.
    pub fn game(&self) -> &Game {
        &self.game
    }

    /// Files and scene of the game.
    pub fn package(&self) -> &Package {
        &self.package
    }

    fn words(&self) -> Words {
        Words(self.package.turkish)
    }

    fn start_sounds(&mut self) {
        // The old output ends before the new one starts.
        self.sound = None;
        for resource in sounds(&self.package.scene) {
            let Some(clip) = self.package.clips.get(&resource.source) else {
                continue;
            };
            if self.sound.is_none() {
                // A computer without speakers still plays the game.
                let Some(mut output) = Playback::start() else {
                    return;
                };
                output.mute(self.muted);
                self.sound = Some(output);
            }
            if let Some(output) = &mut self.sound {
                output.play(clip, resource.gain_db, resource.looped);
            }
        }
        if let Some(output) = &mut self.sound
            && self.mode == Mode::Paused
        {
            output.pause(true);
        }
    }

    /// The window lost the keyboard or shows nothing. A minimized window draws no picture that
    /// could notice this later.
    pub fn pause(&mut self) {
        self.held.clear();
        self.released = true;
        if self.mode == Mode::Playing {
            self.set(Mode::Paused);
        }
    }

    /// The window library reports a held key as new presses. The menu ignores them, so that a
    /// key from the last second of play chooses nothing in it.
    fn mark_repeats(&mut self, raw: &mut RawInput) {
        let menu = self.mode != Mode::Playing;
        let held = &mut self.held;
        raw.events.retain_mut(|event| {
            let Event::Key {
                key,
                pressed,
                repeat,
                ..
            } = event
            else {
                return true;
            };
            *repeat = *pressed && !held.insert(*key);
            if !*pressed {
                held.remove(key);
            }
            !(menu && *repeat)
        });
    }

    fn set(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.opened = mode != Mode::Playing;
        if let Some(sound) = &mut self.sound {
            sound.pause(mode == Mode::Paused);
        }
    }

    fn choose(&mut self, choice: Choice) -> Result<(), SimulationError> {
        match choice {
            Choice::Resume => self.set(Mode::Playing),
            Choice::Restart => {
                self.game = self.package.start()?;
                self.view = self.game.start_view().unwrap_or_default();
                self.played = 0.;
                self.set(Mode::Playing);
                self.start_sounds();
            }
            Choice::Fullscreen => self.fullscreen = !self.fullscreen,
            Choice::Sound => {
                self.muted = !self.muted;
                if let Some(sound) = &mut self.sound {
                    sound.mute(self.muted);
                }
            }
            Choice::Quit => self.quit = true,
        }
        Ok(())
    }

    /// Run one frame: read the input, advance the rules and lay out the picture.
    pub fn frame(
        &mut self,
        ctx: &Context,
        mut raw: RawInput,
        scene: TextureId,
        elapsed: Duration,
    ) -> Result<FullOutput, SimulationError> {
        if std::mem::take(&mut self.silent) {
            self.start_sounds();
        }
        if std::mem::take(&mut self.released) {
            release_buttons(ctx, &mut raw);
        }
        self.mark_repeats(&mut raw);
        let escape = take(&mut raw, Key::Escape, false);
        if take(&mut raw, Key::F11, false) | take(&mut raw, Key::Enter, true) {
            self.fullscreen = !self.fullscreen;
        }
        match self.mode {
            // A game that lost the keyboard waits instead of running on unseen.
            Mode::Playing if !raw.focused => self.pause(),
            Mode::Playing if escape => self.set(Mode::Paused),
            Mode::Paused if escape && raw.focused => self.set(Mode::Playing),
            _ => {}
        }
        let mut controls = Controls::default();
        let mut choice = None;
        let output = ctx.run(raw, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let rect = ui.max_rect();
                    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
                    ui.painter().image(scene, rect, uv, Color32::WHITE);
                    if self.mode == Mode::Playing {
                        self.read(ui, rect, &mut controls);
                    }
                    self.overlay(ui, rect);
                });
            if self.mode != Mode::Playing {
                choice = self.menu(ctx).or(choice);
            }
        });
        if self.mode == Mode::Playing {
            self.advance(&controls, elapsed)?;
        }
        if let Some(choice) = choice {
            self.choose(choice)?;
        }
        Ok(output)
    }

    /// The same keys and buttons as Play in the editor.
    fn read(&self, ui: &Ui, rect: Rect, out: &mut Controls) {
        let viewport = ui.interact(rect, ui.id().with("game"), Sense::click_and_drag());
        if let Some(round) = self.game.round()
            && viewport.clicked_by(PointerButton::Primary)
            && let Some(pos) = viewport.interact_pointer_pos()
        {
            let size = Vec2::new(rect.width(), rect.height());
            let point = pos - rect.min;
            let ray = self.view.ray(size, Vec2::new(point.x, point.y));
            out.destination = ray.plane(Vec3::Y * round.feet, Vec3::Y).or(out.destination);
        }
        if viewport.dragged_by(PointerButton::Secondary) {
            let delta = viewport.drag_delta();
            out.orbit += Vec2::new(delta.x, delta.y);
        }
        ui.input(|i| {
            if viewport.hovered() {
                // The interface turns the wheel sideways while Shift is held to run.
                let wheel = i.smooth_scroll_delta;
                out.zoom += wheel.y + if i.modifiers.shift { wheel.x } else { 0. };
            }
            let held = |key| f32::from(u8::from(i.key_down(key) || i.key_pressed(key)));
            let (forward, left) = if self.package.scene.alternate_keys() {
                (Key::Z, Key::Q)
            } else {
                (Key::W, Key::A)
            };
            let direction = Vec3::new(
                held(Key::ArrowRight).max(held(Key::D)) - held(Key::ArrowLeft).max(held(left)),
                0.,
                held(Key::ArrowDown).max(held(Key::S)) - held(Key::ArrowUp).max(held(forward)),
            );
            if direction != Vec3::ZERO {
                out.direction = direction;
            }
            out.run |= i.modifiers.shift;
            out.jump |= i.key_pressed(Key::Space);
        });
    }

    fn advance(&mut self, controls: &Controls, elapsed: Duration) -> Result<(), SimulationError> {
        let seconds = elapsed.min(Duration::from_millis(250)).as_secs_f32();
        self.played += seconds;
        self.view.orbit(controls.orbit);
        self.view.zoom(controls.zoom);
        if let Some(point) = controls.destination {
            self.game.navigate_to(point);
        }
        if self.game.round().is_none() && self.game.player().is_none() {
            // Nobody to control: the keys move the camera over the ground.
            let speed = self.view.distance.clamp(1.5, 200.) * if controls.run { 1.5 } else { 0.45 };
            self.view.pivot +=
                self.view.ground_direction(controls.direction) * speed * seconds.min(0.1);
        }
        self.game.buttons(controls.run, controls.jump);
        self.game.advance(elapsed, controls.direction, &self.view)?;
        self.game.follow(&mut self.view);
        if self.game.round().is_some_and(|r| r.finished) {
            self.set(Mode::Won);
        }
        Ok(())
    }

    fn score(&self, round: &Round) -> String {
        let label = self.words().pick("Score", "Skor");
        format!("{label} {} / {}", round.score, round.goal)
    }

    fn overlay(&self, ui: &Ui, rect: Rect) {
        let p = ui.painter();
        let chip = |center: Pos2, text: &str, size: f32, color: Color32| {
            let font = FontId::proportional(size);
            let galley = p.layout(text.to_owned(), font, color, rect.width() - 44.);
            let place = Rect::from_center_size(center, galley.size() + vec2(28., 14.));
            p.rect_filled(place, 9, PANEL.gamma_multiply(0.88));
            p.galley(place.min + vec2(14., 7.), galley, color);
        };
        if let Some(round) = self.game.round().filter(|r| r.goal > 0) {
            let text = self.score(round);
            let font = FontId::proportional(18.);
            let width = p.layout_no_wrap(text.clone(), font, ACCENT).size().x + 28.;
            let center = rect.min + vec2(18. + width * 0.5, 36.);
            chip(center, &text, 18., ACCENT);
        }
        let labels = self.package.scene.entities().values();
        let labels = labels.filter(|d| d.components.hud && !d.components.hidden);
        let mut top = rect.center_top() + vec2(0., 22.);
        for data in labels.take(6) {
            let mut job = egui::text::LayoutJob::simple(
                data.name.clone(),
                FontId::proportional(21.),
                ACCENT,
                rect.width() - 40.,
            );
            job.halign = Align::Center;
            let galley = p.layout_job(job);
            let height = galley.size().y.max(27.);
            p.galley(top, galley, ACCENT);
            top.y += height;
        }
        if self.mode == Mode::Playing && self.played < HINT {
            let y = rect.bottom() - 34.;
            chip(pos2(rect.center().x, y), &self.hint(), 15., TEXT);
        }
    }

    /// Keys of this scene in one line.
    fn hint(&self) -> String {
        let words = self.words();
        let keys = if self.package.scene.alternate_keys() {
            "ZQSD"
        } else {
            "WASD"
        };
        let text = if let Some(round) = self.game.round() {
            match (round.goal > 0, round.finish) {
                (true, true) => words.pick(
                    "or click the ground   •   Collect everything, then reach the finish",
                    "veya zemine tıkla   •   Hepsini topla ve bitişe ulaş",
                ),
                (true, false) => words.pick(
                    "or click the ground   •   Collect everything",
                    "veya zemine tıkla   •   Hepsini topla",
                ),
                (false, true) => words.pick(
                    "or click the ground   •   Reach the finish",
                    "veya zemine tıkla   •   Bitişe ulaş",
                ),
                (false, false) => words.pick("or click the ground", "veya zemine tıkla"),
            }
        } else if self.game.player().is_some() {
            words.pick(
                "or arrows: move   •   Shift: run   •   Space: jump",
                "veya oklar: hareket   •   Shift: koş   •   Boşluk: zıpla",
            )
        } else {
            words.pick(
                "or arrows: move the view   •   Right mouse button: turn",
                "veya oklar: gez   •   Sağ fare tuşu: çevir",
            )
        };
        format!("{keys} {text}   •   Esc: {}", words.pick("menu", "menü"))
    }

    fn menu(&mut self, ctx: &Context) -> Option<Choice> {
        // The first pass only measures a new menu and does not paint it. A window that loses the
        // keyboard gets a single picture, so lay the menu out twice before it.
        if self.opened && ctx.current_pass_index() == 0 {
            ctx.request_discard("the menu has just opened");
        }
        let words = self.words();
        let won = self.mode == Mode::Won;
        let shade = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, "shade".into()));
        shade.rect_filled(ctx.content_rect(), 0, Color32::from_black_alpha(130));
        let mut entries = vec![];
        if !won {
            entries.push((Choice::Resume, words.pick("Resume", "Devam et")));
        }
        entries.push(match won {
            true => (Choice::Restart, words.pick("Play again", "Yeniden oyna")),
            false => (Choice::Restart, words.pick("Restart", "Baştan başla")),
        });
        entries.push(match self.fullscreen {
            true => (Choice::Fullscreen, words.pick("Window", "Pencerede göster")),
            false => (Choice::Fullscreen, words.pick("Full screen", "Tam ekran")),
        });
        if self.sound.is_some() {
            entries.push(match self.muted {
                true => (Choice::Sound, words.pick("Sound: off", "Ses: kapalı")),
                false => (Choice::Sound, words.pick("Sound: on", "Ses: açık")),
            });
        }
        entries.push((Choice::Quit, words.pick("Quit", "Çıkış")));
        let heading = if won {
            words.pick("You won!", "Kazandın!")
        } else {
            self.title()
        };
        // The smallest window has room for all entries and a name of three lines.
        let long = heading.chars().count() > 20;
        let tight = ctx.content_rect().height() < 480.;
        let (margin, gap) = if tight { (14, 5.) } else { (26, 9.) };
        let mut choice = None;
        // For the same reason it must not fade in.
        egui::Area::new("menu".into())
            .fade_in(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0., 0.))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1_f32, ACCENT.gamma_multiply(0.6)))
                    .corner_radius(14)
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        ui.set_width(300.);
                        ui.spacing_mut().item_spacing.y = gap;
                        ui.vertical_centered(|ui| {
                            let color = if won { ACCENT } else { TEXT };
                            let size = if long { 19. } else { 27. };
                            ui.label(egui::RichText::new(heading).size(size).color(color));
                            if let Some(round) = self.game.round().filter(|r| r.goal > 0) {
                                let score = self.score(round);
                                ui.label(egui::RichText::new(score).size(16.).color(MUTED));
                            }
                            ui.add_space(7.);
                            for (n, (value, text)) in entries.iter().enumerate() {
                                let button = entry(ui, text);
                                if n == 0 && self.opened {
                                    button.request_focus();
                                }
                                if button.clicked() {
                                    choice = Some(*value);
                                }
                            }
                        });
                    });
            });
        if !ctx.will_discard() {
            self.opened = false;
        }
        choice
    }

    /// Everything to draw in this picture.
    pub fn instances(&self, out: &mut Vec<Instance>) {
        out.clear();
        let scene = &self.package.scene;
        out.extend(self.game.objects().filter_map(|(id, transform)| {
            let data = scene.entities().get(&id)?;
            let c = &data.components;
            if c.hidden || c.marker() {
                return None;
            }
            Some(Instance {
                texture: c.texture.map(|id| source(scene, id)),
                shape: match data.shape {
                    Shape::Mesh(id) => Shape::Mesh(source(scene, id)),
                    shape => shape,
                },
                transform,
                color: data.color,
                selected: false,
            })
        }));
    }

    /// Collectibles still in the scene, for the regression tests.
    #[cfg(test)]
    fn coins(&self) -> usize {
        use rengine_core::Gameplay;
        let scene = self.package.scene.entities();
        let role = |id| scene.get(&id).and_then(|d| d.gameplay);
        let coins = self.game.objects().map(|(id, _)| role(id));
        coins
            .filter(|r| matches!(r, Some(Gameplay::Collectible { .. })))
            .count()
    }
}

/// Wide menu button that shows the keyboard focus as clearly as the pointer.
fn entry(ui: &mut Ui, text: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(300., 42.), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), text));
    let marked = response.hovered() || response.has_focus();
    let (fill, line) = if marked {
        (HOVER, Stroke::new(1.5_f32, ACCENT))
    } else {
        (BUTTON, Stroke::NONE)
    };
    ui.painter().rect(rect, 8, fill, line, StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(17.),
        if marked { ACCENT } else { TEXT },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests;
