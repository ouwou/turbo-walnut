//! What somebody wants of the taskbar, whatever skin it has: parts that are left out, and how large
//! the others are. What is beside a part that is gone moves up, and windows get the room.

use crate::skin::{Align, Element, Kind, Panel, When};

/// What can be left out, as it is called in the settings and in config.toml.
pub const PARTS: [(&str, &str); 9] = [
    ("start", "Start button"),
    ("pins", "Pinned apps"),
    ("media", "Media controls"),
    ("desktops", "Virtual desktops"),
    ("tray", "System tray"),
    ("meter", "CPU and memory"),
    ("language", "Keyboard language"),
    ("notifications", "Notifications"),
    ("clock", "Clock and calendar"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub hide: Vec<String>,
    /// Of icons and of the widest window button, compared to those of the skin.
    pub icons: f32,
    pub buttons: f32,
    /// Whether window buttons say what is on them, or as the skin has it.
    pub titles: Option<bool>,
    /// Whether what is pinned and its windows are one button.
    pub joined: Option<bool>,
}

impl Default for Shape {
    fn default() -> Self {
        Self { hide: vec![], icons: 1.0, buttons: 1.0, titles: None, joined: None }
    }
}

/// How far a frame can be around a part.
const FRAME: f32 = 8.0;
/// How wide window buttons with names are where the skin has none.
const TITLED: f32 = 160.0;
/// What a panel as wide as the screen is measured at.
const WIDE: f32 = 1600.0;

fn part_of(e: &Element) -> Option<&'static str> {
    Some(match (e.kind, &*e.action) {
        (Kind::Pinned, _) => "pins",
        (Kind::Tray, _) | (_, "drawer") => "tray",
        (Kind::Meter, _) | (_, "tasks") => "meter",
        (Kind::Clock, _) | (_, "calendar") => "clock",
        (_, "menu") => "start",
        (_, "language") => "language",
        (_, "notifications") => "notifications",
        (_, a) if a.starts_with("media:") => "media",
        (_, a) if a.starts_with("desktop:") => "desktops",
        _ => return None,
    })
}

type Rect = [f32; 4];

fn union(all: impl Iterator<Item = Rect>) -> Rect {
    let ends = all.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, [x, y, w, h]| {
        [a[0].min(x), a[1].min(y), a[2].max(x + w), a[3].max(y + h)]
    });
    [ends[0], ends[1], ends[2] - ends[0], ends[3] - ends[1]]
}

fn holds(o: Rect, i: Rect, by: f32) -> bool {
    o[0] <= i[0] + by && o[1] <= i[1] + by && o[0] + o[2] >= i[0] + i[2] - by && o[1] + o[3] >= i[1] + i[3] - by
}

/// Takes a part out of the elements of a panel. What is there at other times has to be out already.
/// Where windows have a row of their own above everything, the panel gets narrower: by how much is
/// what comes back.
fn without(all: &mut Vec<Element>, wide: f32, part: &str, shrinks: bool, loose: bool) -> f32 {
    let mut rects: Vec<Rect> = all
        .iter()
        .map(|e| {
            let [x, y, w, h] = e.rect;
            let x = if x < 0.0 { x + wide } else { x };
            [x, y, if w <= 0.0 { (wide - x + w).max(0.0) } else { w }, h]
        })
        .collect();
    // Buttons, lists and all else that is more than decoration.
    let main: Vec<bool> =
        all.iter().map(|e| !e.action.is_empty() || part_of(e).is_some() || e.kind == Kind::Windows).collect();
    let mut gone: Vec<bool> = all.iter().map(|e| part_of(e) == Some(part)).collect();
    if !gone.contains(&true) {
        return 0.0;
    }
    // With what is on each of them, also buttons on a larger one, and what is around only them.
    let own: Vec<Rect> = rects.iter().zip(&gone).filter(|r| *r.1).map(|r| *r.0).collect();
    let around = union(own.iter().copied());
    for i in 0..all.len() {
        let [x, y, w, h] = rects[i];
        let on = |o: &Rect| {
            let (mx, my) = (x + w / 2.0, y + h / 2.0);
            let inside = mx >= o[0] && mx <= o[0] + o[2] && my >= o[1] && my <= o[1] + o[3];
            inside && w <= o[2] * 1.3 + FRAME && h <= o[3] * 1.3 + FRAME
        };
        let frame = |o: &Rect| holds([x, y, w, h], *o, 0.5) && w <= o[2] + FRAME * 4.0;
        // A line that leads to it, and to nothing else.
        let leads = !all[i].points.is_empty()
            && x >= around[0] - FRAME * 4.0
            && x + w >= around[0]
            && x + w <= around[0] + around[2] + FRAME
            && !(0..all.len()).any(|j| {
                let there = main[j] && !gone[j] && all[j].kind != Kind::Windows;
                there && rects[j][0] < x + w && rects[j][0] + rects[j][2] > x
            });
        let others = (0..all.len()).any(|j| main[j] && !gone[j] && holds([x, y, w, h], rects[j], 0.5));
        if !main[i]
            && !all[i].stays
            && !others
            && (own.iter().any(on) || own.iter().any(frame) || frame(&around) || leads)
        {
            gone[i] = true;
        }
    }
    let Some(windows) = all.iter().position(|e| e.kind == Kind::Windows) else { return 0.0 };
    let hole = union(rects.iter().zip(&gone).filter(|r| *r.1).map(|r| *r.0));
    // Left of the windows everything is the other way round.
    let own_row = {
        let ([x, y, w, h], [l, t, r, b]) = (rects[windows], hole);
        (y + h <= t + 1.0 || t + b <= y + 1.0) && l >= x - FRAME && l + r <= x + w + FRAME
    };
    let mirrored = !own_row && hole[0] + hole[2] / 2.0 < rects[windows][0] + rects[windows][2] / 2.0;
    let turn = |r: &mut Rect| r[0] = wide - r[0] - r[2];
    let (mut hole, before) = (hole, rects.clone());
    if mirrored {
        rects.iter_mut().for_each(turn);
        turn(&mut hole);
    }
    let left = hole[0];
    // The end of it may be below something else, such as a round start button.
    let above = |i: &usize| {
        let [x, _, w, _] = rects[*i];
        main[*i] && !gone[*i] && *i != windows && x > left + hole[2] / 2.0 && x + w > left + hole[2]
    };
    let right = (0..all.len()).filter(above).map(|i| rects[i][0]).fold(left + hole[2], f32::min);
    let end = if own_row { rects[windows][0] } else { rects[windows][0] + rects[windows][2] };
    let there = |i: &usize| main[*i] && !gone[*i] && (!own_row || *i != windows);
    let overlap = |r: Rect| r[0] < right - 1.0 && r[0] + r[2] > left + 1.0;
    let mut narrower = 0.0;
    let free = (!own_row || shrinks) && left >= end - FRAME && !(0..all.len()).filter(there).any(|i| overlap(rects[i]));
    if free {
        // Also what is around something, but no lines.
        let solid = |i: &usize| !gone[*i] && rects[*i][2] > 6.0 && (!own_row || *i != windows);
        let ends = (0..all.len()).filter(solid).map(|i| rects[i][0] + rects[i][2]);
        let last = ends.filter(|e| *e <= left + 1.0).fold(end, f32::max);
        let starts = (0..all.len()).filter(solid).map(|i| rects[i][0]).filter(|x| *x >= right - 1.0);
        let next = starts.reduce(f32::min);
        // A line between two parts goes with one of them.
        let is_line = |i: usize, from: f32, to: f32| {
            let [x, _, w, _] = rects[i];
            !main[i] && !gone[i] && w <= 6.0 && x >= from - 1.0 && x + w <= to + 1.0
        };
        let lines: Vec<usize> = (0..all.len()).filter(|&i| is_line(i, last, left)).collect();
        if next.is_none_or(|n| (0..all.len()).any(|i| is_line(i, right, n))) {
            lines.into_iter().for_each(|i| gone[i] = true);
        }
        let by = match next {
            Some(next) => next - last - (left - last).min(next - right).max(0.0),
            None => right - last,
        };
        // A picture of all of it has holes that stay where they are.
        let with_more =
            |i: usize| (0..all.len()).any(|j| main[j] && j != windows && j != i && holds(rects[i], rects[j], 0.5));
        let fixed: Vec<bool> =
            (0..all.len()).map(|i| all[i].image.is_some() && all[i].slice.is_none() && with_more(i)).collect();
        let across = |i: usize| {
            let [x, _, w, _] = rects[i];
            !gone[i] && (own_row || x >= end - 2.0) && x < left - 2.0 && x + w > right - 2.0
        };
        let painted = !loose
            && (0..all.len())
                .any(|i| !main[i] && all[i].image.is_some() && all[i].slice.is_none() && rects[i][2] > wide * 0.5);
        if !painted && !(0..all.len()).any(|i| across(i) && fixed[i]) {
            if own_row {
                narrower = by;
                for [x, _, w, _] in &mut rects {
                    if *x >= right - 2.0 {
                        *x -= by;
                    } else if *x + *w > right {
                        *w -= by;
                    } else if *x < left - 2.0 {
                        *w = w.min((right - by - *x).max(0.0));
                    }
                }
            }
            let start = rects[windows][0];
            let holds_main = |i: usize| (0..all.len()).any(|j| main[j] && j != i && holds(rects[i], rects[j], 0.5));
            let around_more: Vec<bool> = (0..all.len()).map(holds_main).collect();
            let pointed: Vec<bool> = all.iter().map(|e| !e.points.is_empty()).collect();
            for (i, [x, _, w, _]) in rects.iter_mut().enumerate().filter(|r| !own_row && !all[r.0].stays) {
                // Slanted ends go over what is beside them.
                let reach = if pointed[i] { FRAME * 3.0 } else { FRAME };
                if *x >= end - 2.0 && *x + *w <= left + reach && i != windows {
                    *x += by;
                } else if *x >= end - 2.0
                    && *x < if main[i] || pointed[i] { left } else { right } - 2.0
                    && (*x + *w > right - 2.0 || around_more[i] && *x + *w > left + reach)
                {
                    // It may have ended behind what is gone.
                    *w = ((*x + *w).max(right) - *x - by).max(1.0);
                    *x += by;
                    // A shine or a drop that would only be a scrap.
                    gone[i] |= !main[i] && !around_more[i] && *w < before[i][2] * if pointed[i] { 0.99 } else { 0.5 };
                } else if i == windows
                    // What is around windows, or a shine on them.
                    || *x < end
                        && *x + *w > if *x <= start + FRAME { end - FRAME } else { end - 2.0 }
                        && *x + *w <= left + reach
                        && !fixed[i]
                {
                    *w += by;
                }
            }
        }
    }
    if mirrored {
        rects.iter_mut().for_each(turn);
    }
    for (i, e) in all.iter_mut().enumerate() {
        let (dx, dw) = (rects[i][0] - before[i][0], rects[i][2] - before[i][2]);
        e.rect[0] += dx;
        // The left end stays as it is, and so does the right one.
        let middle = before[i][2] / 2.0;
        e.points.iter_mut().filter(|p| p[0] > middle).for_each(|p| p[0] += dw);
        // One that ends some way from the right side still does.
        e.rect[2] = if e.rect[2] <= 0.0 { (e.rect[2] + dx + dw).min(0.0) } else { e.rect[2] + dw };
    }
    let mut gone = gone.into_iter();
    all.retain(|_| !gone.next().unwrap_or(false));
    narrower
}

impl Shape {
    pub fn apply(&self, panel: &mut Panel) {
        let wide = if panel.size[0] > 0.0 { panel.size[0] } else { WIDE };
        let mut hide: Vec<&str> = PARTS.iter().map(|p| p.0).filter(|p| self.hide.iter().any(|h| h == p)).collect();
        // It has its place only while something plays.
        if hide.contains(&"media") {
            panel.elements.retain(|e| e.when != Some(When::Media));
            panel.elements.iter_mut().for_each(|e| e.when = None);
            if let Some(side) = &mut panel.side {
                side.elements.retain(|e| e.when != Some(When::Media));
                side.elements.iter_mut().for_each(|e| e.when = None);
            }
        }
        if !hide.is_empty() {
            let states = if panel.elements.iter().any(|e| e.when.is_some()) {
                vec![Some(When::Media), Some(When::NoMedia)]
            } else {
                vec![None]
            };
            // Some skins always have a place for it.
            hide.sort_by_key(|h| *h != "media");
            let mut all: Vec<Vec<Element>> = Vec::new();
            for state in &states {
                let there = |e: &&Element| state.is_none() || e.when.is_none() || e.when == *state;
                all.push(panel.elements.iter().filter(there).cloned().collect());
            }
            let mut wide = wide;
            for part in &hide {
                // It has one width, whatever plays.
                let by: Vec<f32> = all.iter().map(|a| without(&mut a.clone(), wide, part, true, panel.loose)).collect();
                let shrinks = panel.size[0] > 0.0 && by.iter().all(|b| (b - by[0]).abs() < 0.5);
                for a in &mut all {
                    without(a, wide, part, shrinks, panel.loose);
                }
                if shrinks {
                    wide -= by[0];
                    panel.size[0] = wide;
                }
            }
            for (a, state) in all.iter_mut().zip(&states) {
                a.iter_mut().for_each(|e| e.when = *state);
            }
            panel.elements = all.concat();
        }
        let looks = panel.elements.iter().find(|e| e.kind == Kind::Windows).cloned();
        for e in &mut panel.elements {
            if matches!(e.kind, Kind::Pinned | Kind::Windows | Kind::Tray) {
                e.icon *= self.icons;
            }
            if matches!(e.kind, Kind::Pinned | Kind::Tray) {
                e.row *= self.icons;
            }
            if e.kind == Kind::Windows {
                let titled = e.align != Align::Center;
                match self.titles.unwrap_or(titled) {
                    true if !titled => (e.align, e.row) = (Align::Left, TITLED * self.buttons),
                    true => e.row *= self.buttons,
                    false if titled => (e.align, e.row) = (Align::Center, e.icon + 14.0 + e.gap),
                    false => e.row *= self.icons,
                }
            }
            if let Some(joined) = self.joined.filter(|_| e.kind == Kind::Pinned) {
                // Then they also have to show which one is active, or wants something.
                if let Some(w) = looks.as_ref().filter(|_| joined && !e.joined) {
                    e.selected = e.selected.take().or(w.selected.clone());
                    e.mark = e.mark.take().or(w.mark.clone());
                    if e.image.is_none() && w.image.is_some() {
                        (e.image, e.slice) = (w.image.clone(), w.slice);

                        e.hover_image = w.hover_image.clone().or(e.hover_image.take());
                        (e.selected_image, e.mark_image) = (w.selected_image.clone(), w.mark_image.clone());
                    }
                }
                e.joined = joined;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::side::Edge;
    use crate::skin;

    #[test]
    fn buttons_can_be_as_in_another_skin() {
        for (id, names, joined) in [("win7", true, false), ("win98", false, true), ("cde", false, true)] {
            let shape = Shape { titles: Some(names), joined: Some(joined), ..Default::default() };
            let panel = skin::load_as(id, &Default::default(), &shape).unwrap().panel.unwrap();
            let all = panel.laid_out(1600.0, false);
            let windows = all.iter().find(|e| e.kind == Kind::Windows).unwrap();
            assert_eq!((windows.align != Align::Center, windows.row > 100.0), (names, names), "{id}");
            assert_eq!(crate::panel::joined(&all), joined, "{id}");
        }
    }

    fn all_hidden(hide: &[&str]) -> Vec<(skin::Skin, skin::Skin)> {
        let shape = Shape { hide: hide.iter().map(|h| h.to_string()).collect(), ..Default::default() };
        let shaped = |s: skin::Skin| {
            let mut new = s.clone();
            shape.apply(new.panel.as_mut().unwrap());
            (s, new)
        };
        skin::built_in().into_iter().map(shaped).collect()
    }

    #[test]
    fn parts_go_and_windows_get_the_room() {
        for (part, _) in PARTS {
            for (old, new) in all_hidden(&[part]) {
                let (old, new, name) = (old.panel.unwrap(), new.panel.unwrap(), old.name);
                for media in [true, false] {
                    let wide = if old.size[0] > 0.0 { old.size[0] } else { 1500.0 };
                    let after = new.laid_out(if new.size[0] > 0.0 { new.size[0] } else { wide }, media);
                    let before = old.laid_out(wide, media);
                    assert!(!after.iter().any(|e| part_of(e) == Some(part)), "{name}: {part}");
                    let windows = |all: &[Element]| all.iter().find(|e| e.kind == Kind::Windows).unwrap().rect[2];
                    let shorter = old.size[0] - new.size[0];
                    assert!(windows(&after) >= windows(&before) - shorter - 0.1, "{name}: {part}");
                    // All else that does something is still there, and nothing is on top of another.
                    let count = |all: &[Element]| {
                        all.iter().filter(|e| part_of(e).is_some_and(|p| p != part) || e.kind == Kind::Windows).count()
                    };
                    let kept = |all: &[Element]| all.iter().filter(|e| e.kind == Kind::Windows).count();
                    assert_eq!((count(&after), kept(&after)), (count(&before), 1), "{name}: {part}");
                    let is_on = |all: &[Element], action: &str| {
                        let w = all.iter().find(|e| e.kind == Kind::Windows).unwrap().rect;
                        let same = |e: &&Element| e.action == action;
                        all.iter().find(same).is_some_and(|e| {
                            (0..2).all(|i| e.rect[i] + e.rect[i + 2] > w[i] + 1.0 && e.rect[i] < w[i] + w[i + 2] - 1.0)
                        })
                    };
                    let wide = if new.size[0] > 0.0 { new.size[0] } else { wide };
                    for e in after.iter().filter(|e| !e.action.is_empty()) {
                        let [x, _, wide_e, _] = e.rect;
                        assert!(x >= -0.5 && x + wide_e <= wide + 0.5, "{name} without {part}: {:?}", e.rect);
                        let (on, was) = (is_on(&after, &e.action), is_on(&before, &e.action));
                        assert!(!on || was, "{name} without {part}: {} is on the windows", e.action);
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_but_windows_also_works() {
        let all = PARTS.map(|p| p.0);
        for (_, new) in all_hidden(&all) {
            let panel = new.panel.unwrap();
            for edge in Edge::ALL {
                let size = if edge.is_side() { [panel.thick(edge), 900.0] } else { [1500.0, panel.size[1]] };
                let out = panel.arranged(edge, size, true, &[false; 5]);
                assert_eq!(out.iter().filter(|e| e.kind == Kind::Windows).count(), 1, "{} {edge:?}", new.name);
                assert!(panel.needs(&[false; 5]) > 0.0);
            }
        }
    }
}
