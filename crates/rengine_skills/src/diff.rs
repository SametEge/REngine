//! What an update or a step back would change.

use std::collections::BTreeSet;

use crate::{Package, Tool};

/// Longest table for an exact line comparison. Longer texts show one replaced block.
const MAX_CELLS: usize = 4_000_000;

/// One line of the comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Unchanged line near a change.
    Same(String),
    /// Only in the new version.
    Added(String),
    /// Only in the old version.
    Removed(String),
    /// Unchanged lines that are not listed.
    Gap(usize),
}

/// Differences between two versions of a skill.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    /// Permissions the old version did not ask for.
    pub gained: BTreeSet<Tool>,
    /// Permissions the new version no longer asks for.
    pub lost: BTreeSet<Tool>,
    /// Files that are new.
    pub added: Vec<String>,
    /// Files with other content.
    pub changed: Vec<String>,
    /// Files that disappear.
    pub removed: Vec<String>,
    /// Line changes of all files, in path order.
    pub lines: Vec<(String, Vec<Line>)>,
}

/// Compare two versions.
pub fn compare(old: &Package, new: &Package) -> Diff {
    let (before, after) = (&old.manifest().tools, &new.manifest().tools);
    let mut diff = Diff {
        gained: after.difference(before).copied().collect(),
        lost: before.difference(after).copied().collect(),
        ..Diff::default()
    };
    let paths: BTreeSet<_> = old.files().keys().chain(new.files().keys()).collect();
    for path in paths {
        let (a, b) = (old.files().get(path), new.files().get(path));
        if a == b {
            continue;
        }
        match (a, b) {
            (None, _) => &mut diff.added,
            (_, None) => &mut diff.removed,
            _ => &mut diff.changed,
        }
        .push(path.clone());
        let text = |side: Option<&String>| side.map_or("", String::as_str).to_owned();
        diff.lines.push((path.clone(), lines(&text(a), &text(b))));
    }
    diff
}

fn lines(old: &str, new: &str) -> Vec<Line> {
    let (a, b): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (left, right) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut all: Vec<Line> = a[..start].iter().map(|l| Line::Same((*l).into())).collect();
    let width = right.len() + 1;
    if (left.len() + 1).saturating_mul(width) > MAX_CELLS {
        all.extend(left.iter().map(|l| Line::Removed((*l).into())));
        all.extend(right.iter().map(|l| Line::Added((*l).into())));
    } else {
        // Length of the longest common part of both remainders.
        let mut table = vec![0u32; (left.len() + 1) * width];
        for i in (0..left.len()).rev() {
            for j in (0..right.len()).rev() {
                table[i * width + j] = if left[i] == right[j] {
                    table[(i + 1) * width + j + 1] + 1
                } else {
                    table[(i + 1) * width + j].max(table[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < left.len() || j < right.len() {
            if i < left.len() && j < right.len() && left[i] == right[j] {
                all.push(Line::Same(left[i].into()));
                (i, j) = (i + 1, j + 1);
            } else if j == right.len()
                || (i < left.len() && table[(i + 1) * width + j] >= table[i * width + j + 1])
            {
                all.push(Line::Removed(left[i].into()));
                i += 1;
            } else {
                all.push(Line::Added(right[j].into()));
                j += 1;
            }
        }
    }
    all.extend(a[a.len() - end..].iter().map(|l| Line::Same((*l).into())));
    fold(all)
}

/// Keep two unchanged lines around every change.
fn fold(all: Vec<Line>) -> Vec<Line> {
    const NEAR: usize = 2;
    let changed: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, line)| !matches!(line, Line::Same(_)))
        .map(|(i, _)| i)
        .collect();
    let mut out = Vec::new();
    let mut gap = 0;
    for (i, line) in all.into_iter().enumerate() {
        let at = changed.partition_point(|c| c + NEAR < i);
        if changed.get(at).is_some_and(|c| c.abs_diff(i) <= NEAR) {
            if gap > 0 {
                out.push(Line::Gap(std::mem::take(&mut gap)));
            }
            out.push(line);
        } else {
            gap += 1;
        }
    }
    if gap > 0 {
        out.push(Line::Gap(gap));
    }
    out
}
