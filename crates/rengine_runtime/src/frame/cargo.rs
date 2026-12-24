//! Files and catalog items dragged over the editor: one target, or one clear reason.
use super::*;
use crate::library::{self, Target};
use egui::{Context, Pos2, RawInput, Rect, pos2, vec2};
use rengine_core::{EntityUid, Kind, Transform};
use rengine_ui::{hub::Screen, localize};
use std::path::PathBuf;

const CLOSED: &str = "Open a project first, then drop the file into it.";
const PLAYING: &str = "Stop Play before adding files.";
const DIALOG: &str = "Close the open window before adding files.";
const BUSY: &str = "Finish or dismiss the current request before adding files.";
const OUTSIDE: &str = "Drop files on the scene, Project Files or the chat.";
const SINGLE: &str = "Drop one file here. Project Files accepts several at once.";
const MANY: &str = "Drop up to 32 files at a time.";
const SKILL: &str = "Check this skill · Nothing is installed yet";
const ONE_SKILL: &str = "Drop one skill at a time.";
const NO_SKILL: &str = "Use a SKILL.md file, a skill folder or a ZIP archive.";

/// Files from another application, hovering or released in this pass.
#[derive(Default)]
pub(super) struct External {
    paths: Vec<PathBuf>,
    present: bool,
    released: bool,
    /// The only path is a skill.
    skill: bool,
    /// Area of the open skill window.
    window: Option<Rect>,
}

impl External {
    pub fn read(raw: &RawInput) -> Self {
        let released = !raw.dropped_files.is_empty();
        let paths = if released {
            raw.dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        } else {
            raw.hovered_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        };
        Self {
            paths,
            present: released || !raw.hovered_files.is_empty(),
            released,
            ..Self::default()
        }
    }
    /// Look for a skill, which is the only thing that an open window waits for.
    pub fn look(&mut self, session: &mut EditorSession, window: Option<Rect>) {
        let path = match self.paths.as_slice() {
            [path] if library::kind_of(path).is_err() => Some(path.as_path()),
            _ => None,
        };
        self.skill = session.studio.skills.probe(path);
        self.window = window;
    }
    pub fn present(&self) -> bool {
        self.present
    }
}

/// Work for the session after the interface pass.
pub(super) enum Delivery {
    Import(Vec<PathBuf>, Target),
    Use(EntityUid, Target),
    Skill(PathBuf),
    Refused(&'static str),
}

/// Drop areas of the editor. They cover the panels exactly as they are drawn.
struct Areas {
    files: Rect,
    chat: Rect,
    scene: Rect,
}

impl Areas {
    fn new(screen: Rect, scene: Rect) -> Self {
        let height = rengine_ui::file_height(screen.bottom() - scene.top());
        Self {
            files: Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - height),
                pos2(scene.left(), screen.bottom()),
            ),
            chat: Rect::from_min_max(scene.left_bottom(), pos2(scene.right(), screen.bottom())),
            scene,
        }
    }
}

/// Where the object will appear, or the object that receives a texture or sound.
struct Ghost {
    point: Vec3,
    bounds: Option<Transform>,
}

struct Plan {
    area: Rect,
    /// Center of the explanation.
    label: Pos2,
    text: String,
    /// None checks a skill.
    target: Result<Option<Target>, &'static str>,
    ghost: Option<Ghost>,
}

/// Explain the drop under the pointer and return it once it is released.
pub(super) fn deliver(
    ctx: &Context,
    session: &EditorSession,
    scene: Rect,
    external: &External,
    pointer: Option<Pos2>,
) -> Option<Delivery> {
    let item = egui::DragAndDrop::payload::<EntityUid>(ctx).map(|id| *id);
    if !external.present && item.is_none() {
        return None;
    }
    let pos = pointer.or_else(|| ctx.input(|i| i.pointer.latest_pos()))?;
    let plan = plan(ctx, session, scene, external, item, pos)?;
    if let Some(ghost) = &plan.ghost {
        session
            .camera
            .draw_drop(ctx, scene, ghost.point, ghost.bounds);
    }
    rengine_ui::drop_hint(
        ctx,
        plan.area,
        plan.label,
        &localize(&plan.text, session.turkish()),
        plan.target.is_ok(),
    );
    if !external.released && !(item.is_some() && ctx.input(|i| i.pointer.any_released())) {
        return None;
    }
    Some(match (plan.target, item) {
        (Err(reason), _) => Delivery::Refused(reason),
        (Ok(None), _) => Delivery::Skill(external.paths.first()?.clone()),
        (Ok(Some(target)), Some(id)) => Delivery::Use(id, target),
        (Ok(Some(target)), None) => Delivery::Import(external.paths.clone(), target),
    })
}

fn plan(
    ctx: &Context,
    session: &EditorSession,
    scene: Rect,
    external: &External,
    item: Option<EntityUid>,
    pos: Pos2,
) -> Option<Plan> {
    let screen = ctx.content_rect();
    let refuse = |area: Rect, label: Pos2, reason: &'static str| {
        Some(Plan {
            area,
            label,
            text: reason.into(),
            target: Err(reason),
            ghost: None,
        })
    };
    if session.files.view.screen != Screen::Editor {
        return refuse(screen, screen.center_top() + vec2(0., 42.), CLOSED);
    }
    let areas = Areas::new(screen, scene);
    // Below the viewport toolbar and above its status line.
    let above = pos2(scene.center().x, scene.top() + 76.);
    let window = external
        .window
        .filter(|area| external.present && area.contains(pos));
    let blocked = if session.play.is_some() {
        Some(PLAYING)
    } else if window.is_none() && ctx.memory(|m| m.top_modal_layer().is_some()) {
        Some(DIALOG)
    } else if session.studio.active() {
        Some(BUSY)
    } else {
        None
    };
    if let Some(reason) = blocked {
        return refuse(scene, above, reason);
    }
    let accept = |area: Rect, label: Pos2, text: String, target: Target| {
        Some(Plan {
            area,
            label,
            text,
            target: Ok(Some(target)),
            ghost: None,
        })
    };
    let skill = |area: Rect, label: Pos2| {
        Some(Plan {
            area,
            label,
            text: SKILL.into(),
            target: Ok(None),
            ghost: None,
        })
    };
    let count = external.paths.len();
    if let Some(area) = window {
        return match count {
            2.. => refuse(area, area.center(), ONE_SKILL),
            _ if external.skill => skill(area, area.center()),
            _ => refuse(area, area.center(), NO_SKILL),
        };
    }
    if areas.files.contains(pos) {
        let label = areas.files.center();
        return match (item, count) {
            // A catalog item is already here.
            (Some(_), _) => None,
            (_, n) if n > library::QUEUE => refuse(areas.files, label, MANY),
            (_, 2..) => accept(
                areas.files,
                label,
                format!("Add {count} files to the project"),
                Target::Files,
            ),
            _ if external.skill => skill(areas.files, label),
            _ => match kind(session, external, item) {
                Ok(_) => accept(
                    areas.files,
                    label,
                    "Add to the project".into(),
                    Target::Files,
                ),
                Err(reason) => refuse(areas.files, label, reason),
            },
        };
    }
    let chat = areas.chat.contains(pos);
    if !chat && !areas.scene.contains(pos) {
        // Letting go of a catalog item elsewhere simply cancels the drag.
        return match item {
            Some(_) => None,
            None => refuse(scene, above, OUTSIDE),
        };
    }
    let (area, label) = if chat {
        (areas.chat, areas.chat.center())
    } else {
        (areas.scene, above)
    };
    if count > 1 {
        return refuse(area, label, SINGLE);
    }
    if external.skill {
        return skill(area, label);
    }
    let kind = match kind(session, external, item) {
        Ok(kind) => kind,
        Err(reason) => return refuse(area, label, reason),
    };
    if chat {
        let text = "Attach to chat · Nothing is sent".into();
        return accept(area, label, text, Target::Chat);
    }
    let hit = session.camera.surface(scene, pos, &session.project);
    if kind == Kind::Model {
        let (_, point) = hit?;
        let mut plan = accept(
            area,
            label,
            "Place here".into(),
            Target::Scene(point.to_array(), None),
        )?;
        plan.ghost = Some(Ghost {
            point,
            bounds: item.and_then(|id| session.preview_transform(id, point.to_array())),
        });
        return Some(plan);
    }
    let Some((id, point, object)) = hit.and_then(|(id, point)| {
        let id = id?;
        Some((id, point, session.project.entities().get(&id)?))
    }) else {
        return refuse(area, label, library::NEEDS_OBJECT);
    };
    let name = object.name.rsplit(" / ").next().unwrap_or_default();
    let mut plan = accept(
        area,
        label,
        format!("Apply to {name}"),
        Target::Scene(point.to_array(), Some(id)),
    )?;
    plan.ghost = Some(Ghost {
        point,
        bounds: Some(object.transform),
    });
    Some(plan)
}

fn kind(
    session: &EditorSession,
    external: &External,
    item: Option<EntityUid>,
) -> Result<Kind, &'static str> {
    if let Some(id) = item {
        let resource = session.project.resources().get(&id);
        return resource.map(|r| r.kind).ok_or(OUTSIDE);
    }
    external
        .paths
        .first()
        .map_or(Err(library::FORMAT), |path| library::kind_of(path))
}
