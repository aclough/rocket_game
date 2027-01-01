//! The rocket itself, drawn from its design (30_ANIMATIONS.md §3.3): on
//! the pad, and out on the climb when it stages or something breaks.
//! Everything is in metres and in proportion.

use super::descent::widest;
use super::docking::paint_world;
use super::scene::{dots, heading, scatter, Moment};
use super::*;
use crate::launch::FlightEvent;
use crate::location::LocationId;
use crate::scene::{SceneEnding, Stack, SPLAY};
use crate::ui::Playing;
use ratatui::symbols::Marker;
use ratatui::widgets::canvas::{Canvas, Context};

/// What the picture looks at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Shot {
    /// The rocket on the pad, until it has climbed out of the picture.
    Pad,
    /// Alongside it on the climb.
    Close,
    /// The whole climb from far off.
    Climb,
}

impl Shot {
    /// A routine launch has no time for close-ups after the pad. A full
    /// one looks close at every staging, and at a fault while it is read.
    pub(super) fn of(playing: &Playing, now: &Moment) -> Shot {
        let (scene, timeline, at) = (&playing.scene, &playing.timeline, playing.at);
        let Some(i) = timeline.step_at(now.then) else { return Shot::Pad };
        let event = scene.steps[i].event;
        if event == (FlightEvent::Ignition { group: 0 }) || matches!(scene.ending, SceneEnding::Held(_)) {
            return Shot::Pad;
        }
        let struck = timeline.fault_times[i].is_some_and(|t| {
            at >= t && (now.since_lost.is_some() || at < t + timeline.fault_s * scene.steps[i].faults.len() as f64)
        });
        let staging = matches!(event, FlightEvent::Separation { .. } | FlightEvent::Ignition { .. });
        if scene.full && (staging || struck) { Shot::Close } else { Shot::Climb }
    }
}

/// Where a piece of the rocket is and which way it points.
#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub(super) x: f64,
    pub(super) y: f64,
    /// Unit vector from its tail to its nose.
    pub(super) dx: f64,
    pub(super) dy: f64,
}

impl Pose {
    /// The point `along` it from the tail and `across` to its right.
    pub(super) fn at(&self, along: f64, across: f64) -> (f64, f64) {
        (self.x + self.dx * along + self.dy * across, self.y + self.dy * along - self.dx * across)
    }

    /// Where a piece of the stack is, for the stack's own pose.
    pub(super) fn of(&self, p: &Piece) -> Pose {
        let (x, y) = self.at(p.along, p.across);
        Pose { x, y, ..*self }
    }

    pub(super) fn turned(self, angle: f64) -> Pose {
        let (s, c) = angle.sin_cos();
        Pose { dx: self.dx * c - self.dy * s, dy: self.dy * c + self.dx * s, ..self }
    }
}

/// One stage's body, or the nose, on the stack.
pub(super) struct Piece {
    group: usize,
    /// From the bottom of the stack, and from its middle line.
    pub(super) along: f64,
    pub(super) across: f64,
    length: f64,
    pub(super) width: f64,
    /// Comes to a point: the nose, a capsule, the tops of side boosters.
    pointed: bool,
    pub(super) engines: bool,
    pub(super) legs: bool,
    fins: bool,
    vacuum: bool,
    /// Nothing above it: where a vacuum-only craft has its cabin.
    top: bool,
}

impl Piece {
    /// How far its engine bells stick out below it: not at all from a
    /// squat body, which has them behind its shield.
    pub(super) fn bell(&self) -> f64 {
        if self.vacuum {
            return if self.engines { self.width * 0.16 } else { 0.0 };
        }
        if self.engines && self.length > 2.0 * self.width { self.width * 0.45 } else { 0.0 }
    }

    /// Stands on legs that are out all the time.
    pub(super) fn splayed(&self) -> bool {
        self.vacuum && self.legs
    }

    /// How far below it the ground is when it stands: under its bells,
    /// or its feet if they are out.
    pub(super) fn foot(&self) -> f64 {
        if self.splayed() { self.width * 0.24 } else { self.bell() }
    }

    /// From its middle line to the widest it gets, feet and all.
    pub(super) fn half_span(&self) -> f64 {
        self.width / 2.0 * if self.splayed() { SPLAY } else { 1.0 }
    }

    /// How wide its flame is at the bells.
    fn plume(&self) -> f64 {
        if self.vacuum { self.width * 0.35 } else { self.width }
    }

    pub(super) fn group(&self) -> usize {
        self.group
    }

    pub(super) fn paint(&self, ctx: &mut Context, pose: Pose, dot: f64, color: Color) {
        if self.vacuum {
            return self.paint_bare(ctx, pose, dot, color);
        }
        let mut body = Vec::new();
        let cone = if !self.pointed { 0.0 } else if self.engines { (self.width * 1.5).min(self.length * 0.7) } else { self.length };
        // A dot's gap shows where one stage ends and the next begins.
        let length = (self.length - 1.5 * dot).max(dot);
        let bell = self.bell();
        let mut s = -bell;
        while s <= length {
            let half = if s < 0.0 {
                self.width * (0.2 - 0.25 * s / bell)
            } else if s > length - cone {
                self.width / 2.0 * ((length - s) / cone).sqrt()
            } else {
                self.width / 2.0
            };
            let mut r = -half;
            while r <= half {
                body.push(pose.at(s, r));
                r += dot * 0.5;
            }
            s += dot * 0.5;
        }
        // Legs folded against its foot, and fins out near its top.
        let mut kit = Vec::new();
        let edge = self.width / 2.0;
        for side in [-1.0, 1.0] {
            if self.legs {
                let high = (length * 0.2).max(3.0 * dot);
                for k in 0..=(high / dot) as i32 {
                    let up = k as f64 * dot;
                    let out = (self.width * 0.14 * (1.0 - up / high)).max(dot);
                    kit.extend((0..=(out / dot * 2.0) as i32).map(|j| pose.at(up, side * (edge + j as f64 * dot * 0.5))));
                }
            }
            if self.fins {
                let (at, out) = ((length - cone) * 0.93, (self.width * 0.4).max(3.0 * dot));
                for j in 0..=(out / dot * 2.0) as i32 {
                    kit.extend([0.0, dot].map(|up| pose.at(at + up, side * (edge + j as f64 * dot * 0.5))));
                }
            }
        }
        dots(ctx, &kit, Color::DarkGray);
        dots(ctx, &body, color);
    }

    /// A craft that never meets air: round tanks about a middle, a cabin
    /// on top, its bell tucked under it and its legs splayed.
    fn paint_bare(&self, ctx: &mut Context, pose: Pose, dot: f64, color: Color) {
        let (w, bell) = (self.width, self.bell());
        let length = (self.length - 1.5 * dot).max(dot);
        let deck = if self.top { length * 0.6 } else { length };
        // Is there something of it at `s` along and `r` across?
        let solid = |s: f64, r: f64| {
            let r = r.abs();
            if s < 0.0 {
                return r <= w * (0.07 - 0.1 * s / bell.max(1e-9));
            }
            if s > deck {
                // The cabin, its corners cut off.
                let up = (s - deck) / (length - deck).max(1e-9);
                return r <= w * (0.3 - 0.14 * ((up - 0.6) / 0.4).max(0.0));
            }
            let plate = s < dot || s > deck - dot;
            let tank = ((r - w * 0.33) / (w * 0.15)).powi(2) + ((s - deck / 2.0) / (deck * 0.46)).powi(2) <= 1.0;
            r <= w * 0.14 || tank || (plate && r <= w * 0.48)
        };
        let (mut body, mut legs) = (Vec::new(), Vec::new());
        let step = dot * 0.5;
        for i in (-bell / step) as i32..=(length / step) as i32 {
            for j in (-w / 2.0 / step) as i32..=(w / 2.0 / step) as i32 {
                let (s, r) = (i as f64 * step, j as f64 * step);
                if solid(s, r) {
                    body.push(pose.at(s, r));
                }
            }
        }
        if self.legs {
            let (foot, out) = (self.foot(), self.half_span() - w * 0.08);
            let mut strut = |from: (f64, f64), to: (f64, f64)| {
                let n = ((from.0 - to.0).hypot(from.1 - to.1) / step).ceil().max(1.0) as i32;
                legs.extend((0..=n).map(|k| k as f64 / n as f64).map(|f| pose.at(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f)));
            };
            for side in [-1.0, 1.0] {
                strut((deck * 0.95, side * w * 0.48), (-foot, side * out));
                strut((deck * 0.05, side * w * 0.48), (deck * 0.3 - foot * 0.7, side * (w * 0.48 + (out - w * 0.48) * 0.7)));
                strut((-foot, side * (out - w * 0.08)), (-foot, side * (out + w * 0.08)));
            }
        }
        dots(ctx, &legs, Color::DarkGray);
        dots(ctx, &body, color);
    }
}

/// The stack's pieces from `from` up, and how long it is.
pub(super) fn pieces(stack: &Stack, from: usize, dot: f64) -> (Vec<Piece>, f64) {
    // Nothing is too thin to see.
    let wide = |d: f64| d.max(2.0 * dot);
    let mut out = Vec::new();
    let mut along = 0.0;
    let mut top = 0.0;
    for (group, stages) in stack.groups.iter().enumerate().skip(from) {
        let Some(core) = stages.first() else { continue };
        let core_width = wide(core.diameter_m);
        let mut edge = [core_width / 2.0; 2];
        for (i, s) in stages.iter().enumerate() {
            let width = wide(s.diameter_m);
            // The core in the middle, side boosters out to either side.
            let across = if i == 0 { 0.0 } else {
                let side = (i - 1) % 2;
                let middle = edge[side] + dot + width / 2.0;
                edge[side] = middle + width / 2.0;
                if side == 0 { -middle } else { middle }
            };
            out.push(Piece {
                group, along, across, width, length: s.length_m.max(3.0 * dot),
                pointed: s.pointed, engines: s.engines > 0,
                legs: s.legs, fins: s.fins, vacuum: s.vacuum,
                top: stack.groups.iter().skip(group + 1).all(|g| g.is_empty()),
            });
        }
        along += core.length_m.max(3.0 * dot);
        top = core_width;
    }
    let Some(nose_m) = stack.nose_m else { return (out, along) };
    let width = wide(nose_m).max(top);
    let nose = width * 2.0;
    out.push(Piece {
        group: stack.groups.len(), along, across: 0.0, length: nose, width, pointed: true, engines: false,
        legs: false, fins: false, vacuum: false, top: true,
    });
    (out, along + nose)
}

pub(super) fn group_color(group: usize) -> Color {
    if group.is_multiple_of(2) { Color::White } else { Color::Gray }
}

/// The picture's size in metres, and the size of a dot: Braille has two
/// across and four down to a character, so a dot is square.
pub(super) struct View {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) dot: f64,
}

impl View {
    /// Room for `high` metres up and `wide` across.
    pub(super) fn fitting(area: Rect, wide: f64, high: f64) -> View {
        let (w, h) = (area.width.max(1) as f64 * 2.0, area.height.max(1) as f64 * 4.0);
        let dot = (high / h).max(wide / w).max(1e-6);
        View { width: w * dot, height: h * dot, dot }
    }

    pub(super) fn draw(&self, frame: &mut Frame, area: Rect, floor: f64, paint: impl Fn(&mut Context)) {
        frame.render_widget(
            Canvas::default().marker(Marker::Braille)
                .x_bounds([-self.width / 2.0, self.width / 2.0])
                .y_bounds([floor, floor + self.height])
                .paint(paint),
            area,
        );
    }
}

/// Flames behind every engine of the lowest group, spilling along the
/// ground if there is one at 0.
pub(super) fn paint_flames(ctx: &mut Context, all: &[(Piece, Pose)], at: f64, strength: f64, ground: bool, dot: f64) {
    let Some(low) = all.first().map(|(p, _)| p.group) else { return };
    let tick = (at * 25.0) as u64;
    for (k, (p, from)) in all.iter().filter(|(p, _)| p.group == low && p.engines).enumerate() {
        let k = k as u64 * 5000;
        for (color, long, count) in [(Color::Red, 5.0, 90.0), (Color::Yellow, 3.0, 70.0)] {
            let long = p.plume().max(5.0 * dot) * long * strength;
            let flame: Vec<(f64, f64)> = (0..(count * strength) as u64).map(|n| {
                let back = scatter(tick * 97 + n + k) * long;
                let side = (scatter(tick * 89 + n + k + 500) - 0.5) * p.plume() * (1.0 - 0.6 * back / long);
                let (x, y) = from.at(-p.bell() - back, side);
                if ground && y < 0.0 { (x + side.signum() * -y, -y * 0.15 * scatter(n + k)) } else { (x, y) }
            }).collect();
            dots(ctx, &flame, color);
        }
    }
}

/// The stack coming apart `t` seconds after `group` blew up: each piece
/// tumbles away from where it was, and a fireball glows, thins and falls.
pub(super) fn paint_breakup(ctx: &mut Context, all: &[(Piece, Pose)], group: usize, t: f64, dot: f64, ground: bool) {
    let length: f64 = all.iter().map(|(p, _)| p.length).sum();
    let Some((source, at)) = all.iter().find(|(p, _)| p.group == group).or(all.first()) else { return };
    let (cx, cy) = at.at(source.length * 0.4, 0.0);
    let out = 1.0 - (-2.5 * t).exp();
    let above = |y: f64| !ground || y >= 0.0;
    for (n, (p, was)) in all.iter().enumerate() {
        // The stage itself is gone.
        if p.group == group {
            continue;
        }
        let n = n as u64;
        let (mx, my) = was.at(p.length / 2.0, 0.0);
        let push = ((mx - cx) * at.dx + (my - cy) * at.dy).signum() * length * 0.12 * out;
        let aside = (scatter(n + 700) - 0.5) * length * 0.3 * out;
        let (x, y) = was.at(push, aside);
        let fallen = Pose { x, y: y - length * 0.05 * t * t, ..*was }.turned((scatter(n + 800) - 0.5) * 2.2 * t);
        let fallen = Pose { y: if ground { fallen.y.max(0.0) } else { fallen.y }, ..fallen };
        p.paint(ctx, fallen, dot, group_color(p.group));
    }
    ctx.layer();
    let left = (260.0 * (1.0 - t / 3.5)).max(0.0) as u64;
    let hot = |n: u64| t < 0.25 || scatter(n + 900) > t / 1.2;
    let cloud: Vec<(u64, (f64, f64))> = (0..left).map(|n| {
        let (angle, far) = (scatter(n + 300) * std::f64::consts::TAU, scatter(n + 400).sqrt() * length * 0.45 * out);
        (n, (cx + angle.cos() * far, cy + angle.sin() * far - length * 0.04 * t * t))
    }).filter(|(_, (_, y))| above(*y)).collect();
    for (color, bright) in [(Color::Red, false), (if t < 0.25 { Color::White } else { Color::Yellow }, true)] {
        let some: Vec<_> = cloud.iter().filter(|(n, _)| hot(*n) == bright).map(|(_, c)| *c).collect();
        dots(ctx, &some, color);
    }
}

/// A flash at the engines when something breaks and it goes on.
pub(super) fn paint_flash(ctx: &mut Context, now: &Moment, pose: Pose, dot: f64) {
    if now.since_fault.is_some_and(|t| t < 1.2 && ((t * 8.0) as u64).is_multiple_of(2)) {
        let (x, y) = pose.at(0.0, 5.0 * dot);
        ctx.print(x, y, Span::styled("✸", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)));
    }
}

/// The ground at `y`, if it is still in the picture.
fn paint_left_behind(ctx: &mut Context, view: &View, y: f64) {
    let (w, dot, floor) = (view.width, view.dot, -view.height / 2.0);
    if y < floor {
        return;
    }
    let line: Vec<_> = (0..=(w / dot) as i32).map(|i| (i as f64 * dot - w / 2.0, y - dot)).collect();
    dots(ctx, &line, Color::Gray);
    let soil: Vec<_> = (0..(w / dot * 2.0) as u64).map(|k| (
        (scatter(k + 60) - 0.5) * w, y - dot * 2.0 - scatter(k + 160) * view.height * 0.12,
    )).filter(|(_, y)| *y > floor).collect();
    dots(ctx, &soil, Color::DarkGray);
}

pub(super) fn draw_pad(frame: &mut Frame, area: Rect, playing: &Playing, now: &Moment) {
    let stack = &playing.scene.stack;
    let (_, length) = pieces(stack, 0, 0.0);
    let view = View::fitting(area, (length * 0.6).max(widest(stack) * 1.6), length * 1.35);
    let dot = view.dot;
    let (all, length) = pieces(stack, 0, dot);
    let half = all.iter().map(|p| p.across.abs() + p.half_span()).fold(0.0, f64::max);
    // It strains for the first half of the ignition, then goes.
    let gone = match playing.timeline.step_at(now.then) {
        Some(i) if !matches!(playing.scene.ending, SceneEnding::Held(_)) =>
            ((playing.timeline.progress(i, now.then) - 0.5) / 0.5).max(0.0),
        _ => 0.0,
    };
    let clear = all.iter().map(|p| if p.along == 0.0 { p.foot() } else { 0.0 }).fold(0.0, f64::max) + 2.0 * dot;
    let pose = Pose { x: 0.0, y: clear + gone * gone * view.height * 1.25, dx: 0.0, dy: 1.0 };
    let place = |p: Piece| { let at = pose.of(&p); (p, at) };
    let standing: Vec<(Piece, Pose)> = pieces(stack, 0, dot).0.into_iter().map(place).collect();

    view.draw(frame, area, -view.height * 0.06, |ctx| {
        let ground: Vec<(f64, f64)> = (0..=(view.width / dot) as i32)
            .flat_map(|i| [(i as f64 * dot - view.width / 2.0, -dot), (i as f64 * dot - view.width / 2.0, -2.0 * dot)])
            .collect();
        dots(ctx, &ground, Color::Blue);
        // The tower, with an arm to every stage until it lights.
        let (left, wide, top) = (-half - 9.0 * dot, 4.0 * dot, length * 1.04);
        let mut tower = Vec::new();
        for i in 0..=(top / dot) as i32 {
            let y = i as f64 * dot;
            let zig = (i % 8 - 4).abs() as f64 / 4.0;
            tower.extend([(left, y), (left - wide, y), (left - wide * zig, y)]);
        }
        if now.countdown.is_some() {
            for p in all.iter().filter(|p| p.across == 0.0) {
                for i in 0..((-half - left) / dot) as i32 {
                    tower.push((left + i as f64 * dot, p.along + p.length * 0.8));
                }
            }
        }
        dots(ctx, &tower, Color::DarkGray);
        ctx.layer();

        if let Some(t) = now.since_lost {
            let group = playing.timeline.step_at(now.then).map_or(0, |i| playing.scene.steps[i].event.group_index());
            paint_breakup(ctx, &standing, group, t, dot, true);
        } else {
            if now.flame > 0.0 {
                paint_flames(ctx, &standing, now.at, now.flame, true, dot);
                ctx.layer();
            }
            for (p, at) in &standing {
                p.paint(ctx, *at, dot, group_color(p.group));
            }
            ctx.layer();
        }
        // Smoke rolls out along the ground, and hangs there.
        if let Some(t) = now.smoke {
            let spread = view.width * 0.5 * (1.0 - (-t * 1.6).exp());
            let smoke: Vec<(f64, f64)> = (0..(500.0 * t.min(1.0)) as u64).map(|n| {
                let across = (scatter(n + 50) - 0.5) * 2.0;
                let high = length * 0.2 * (1.0 - across * across) * t.min(1.0);
                (across * spread, scatter(n + 150).powi(2) * high)
            }).collect();
            dots(ctx, &smoke, Color::Gray);
        }
        paint_flash(ctx, now, pose, dot);
        if let Some(left) = now.countdown {
            ctx.print(half + 8.0 * dot, length * 0.6, Span::styled(
                format!("T-{left}"), Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            ));
        }
    });
}

/// Alongside it as it stages and burns: on the climb, or with the place
/// it is leaving, `from`, behind it.
pub(super) fn draw_close(frame: &mut Frame, area: Rect, playing: &Playing, now: &Moment, from_place: Option<LocationId>) {
    let (scene, timeline) = (&playing.scene, &playing.timeline);
    let stack = &scene.stack;
    let event = timeline.step_at(now.then).map(|i| scene.steps[i].event);
    // How many groups are gone, and whether the last is still in sight.
    let gone = scene.steps.iter().zip(&timeline.step_starts)
        .filter(|(_, &start)| start <= now.then)
        .filter_map(|(s, _)| match s.event { FlightEvent::Separation { group } => Some(group + 1), _ => None })
        .max().unwrap_or(0);
    let staging = matches!(event, Some(FlightEvent::Separation { .. } | FlightEvent::Ignition { .. }));
    let from = if staging && gone > 0 { gone - 1 } else { gone };

    let (dx, dy) = heading(now.climb);
    let (_, length) = pieces(stack, from, 0.0);
    let span = length * 1.5;
    // A squat craft is wider than it is long.
    let room = (length * 0.3).max(widest(stack) * 1.4);
    let view = View::fitting(area, span * dx + room, span * dy + room);
    let dot = view.dot;
    let (all, length) = pieces(stack, from, dot);
    // The picture follows what flies on; what is dropped falls behind.
    let pose = Pose { x: -dx * length * 0.45, y: -dy * length * 0.45, dx, dy };
    // What was dropped stops where it was when all is lost.
    let ago = now.dropped.last().map_or(0.0, |(_, ago)| *ago) - now.since_lost.unwrap_or(0.0);
    let on = all.iter().position(|p| p.group >= gone).unwrap_or(0);
    let placed: Vec<(Piece, Pose)> = all.into_iter().map(|p| {
        let at = if p.group >= gone { pose.of(&p) } else {
            // Back, slowly and then faster as the next one lights, and
            // the boosters outwards.
            let back = length * (0.05 * ago + 0.22 * ago * ago);
            let side = if p.across == 0.0 { 0.0 } else { p.across.signum() };
            let (x, y) = pose.at(p.along - back, p.across + side * length * 0.12 * ago);
            Pose { x, y, ..pose }.turned(if side < 0.0 { 0.12 } else { -0.12 } * ago * ago)
        };
        (p, at)
    }).collect();

    // How high the ground is: where the whole of it stood until it
    // dropped a stage or lit. A stage it drops falls back just as fast,
    // and so stays standing there.
    let whole = pieces(stack, 0, dot).1;
    let bell = placed.iter().map(|(p, _)| if p.along == 0.0 { p.foot() } else { 0.0 }).fold(0.0, f64::max);
    let left = if gone > 0 { timeline.step_starts[0] } else { timeline.step_starts.get(1).copied().unwrap_or(timeline.ending_start) * 0.5 };
    let since = (now.then - left).max(0.0);
    let ground = pose.y - bell - (whole - length) - whole * (0.05 * since + 0.22 * since * since);

    view.draw(frame, area, -view.height / 2.0, |ctx| {
        // Stars, or wisps of cloud, going by.
        let (w, h) = (view.width, view.height);
        let sky: Vec<(f64, f64)> = (0..45).map(|n| {
            let by = now.then * length * 0.12;
            let (x, y) = (scatter(n) * w - dx * by, scatter(n + 1000) * h - dy * by);
            (x.rem_euclid(w) - w / 2.0, y.rem_euclid(h) - h / 2.0)
        }).collect();
        dots(ctx, &sky, Color::DarkGray);
        match from_place {
            Some(place) if place.surface().is_some() => paint_left_behind(ctx, &view, ground),
            Some(place) => paint_world(ctx, &view, place, now.then),
            None => {}
        }
        ctx.layer();

        if let Some(t) = now.since_lost {
            let group = event.map_or(gone, |e| e.group_index()).max(from);
            paint_breakup(ctx, &placed, group, t, dot, false);
            return;
        }
        for (p, at) in &placed[..on] {
            p.paint(ctx, *at, dot, Color::Gray);
        }
        ctx.layer();
        if now.flame > 0.0 {
            paint_flames(ctx, &placed[on..], now.at, now.flame, false, dot);
            ctx.layer();
        }
        for (p, at) in &placed[on..] {
            p.paint(ctx, *at, dot, group_color(p.group));
        }
        if let Some((_, tail)) = placed.get(on) {
            paint_flash(ctx, now, *tail, dot);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::scene;
    use crate::scene::StageShape;

    fn shot(p: &mut Playing, at: f64) -> Shot {
        p.at = at;
        Shot::of(p, &Moment::of(p))
    }

    /// In full it looks close at every staging and at a fault while that
    /// is read; a routine one only at the pad.
    #[test]
    fn the_picture_cuts_to_what_matters() {
        let cfg = crate::balance_config::AnimationConfig::default();
        let good = || SceneEnding::Good("Away".into());
        let shots = |p: &mut Playing| {
            let starts = p.timeline.step_starts.clone();
            starts.iter().map(|t| shot(p, t + 0.01)).collect::<Vec<_>>()
        };
        use Shot::*;
        let mut p = Playing::new(scene(6, &[], good(), true), &cfg);
        assert_eq!(shot(&mut p, 0.0), Pad);
        assert_eq!(shots(&mut p), [Pad, Climb, Climb, Close, Close, Climb]);
        let mut p = Playing::new(scene(6, &[], good(), false), &cfg);
        assert_eq!(shots(&mut p), [Pad, Climb, Climb, Climb, Climb, Climb]);

        let mut p = Playing::new(scene(6, &[2], good(), true), &cfg);
        let hit = p.timeline.fault_times[2].unwrap();
        assert_eq!([hit - 0.01, hit + 0.01, hit + cfg.fault_s + 0.01].map(|t| shot(&mut p, t)), [Climb, Close, Climb]);

        // It stays with a wreck, and with one that never left the pad.
        let mut lost = scene(3, &[2], SceneEnding::Lost("Gone".into()), true);
        lost.steps[2].faults[0].consequence = crate::flaw::FlawConsequence::StageLoss;
        let mut p = Playing::new(lost, &cfg);
        let end = p.timeline.end;
        assert_eq!(shot(&mut p, end), Close);
        let mut p = Playing::new(scene(1, &[0], SceneEnding::Held("Held".into()), true), &cfg);
        let end = p.timeline.end;
        assert_eq!(shot(&mut p, end), Pad);
    }

    /// The core stands in the middle with its boosters beside it and
    /// touching nothing, each group on top of the last.
    #[test]
    fn the_stack_is_put_together_in_order() {
        let shape = |d: f64| StageShape::plain(d, d * 10.0, 1);
        let stack = Stack { groups: vec![vec![shape(4.0), shape(2.0), shape(2.0), shape(1.0)], vec![shape(3.0)]], nose_m: Some(0.0) };
        let (all, length) = pieces(&stack, 0, 0.1);
        let across: Vec<f64> = all.iter().map(|p| p.across).collect();
        for (got, want) in across.iter().zip([0.0, -3.1, 3.1, -4.7, 0.0, 0.0]) {
            assert!((got - want).abs() < 1e-9, "{across:?}");
        }
        assert_eq!((all[4].along, all[5].along, length), (40.0, 70.0, 76.0));
        assert_eq!(pieces(&stack, 1, 0.1).0.len(), 2, "without what has gone");
    }

    /// Any rocket draws at any moment, at any size: one with nothing in
    /// its tanks, one with no stages, a lost one and one held.
    #[test]
    fn every_rocket_can_be_drawn() {
        let cfg = crate::balance_config::AnimationConfig::default();
        let flat = StageShape::plain(0.0, 0.0, 0);
        for groups in [vec![], vec![vec![]], vec![vec![flat.clone()], vec![flat; 5]]] {
            for (reached, ending) in [
                (6, SceneEnding::Good("Away".into())), (1, SceneEnding::Held("Held".into())),
                (1, SceneEnding::Lost("Gone".into())), (4, SceneEnding::Lost("Gone".into())), (5, SceneEnding::Lost("Gone".into())),
            ] {
                let lost = matches!(ending, SceneEnding::Lost(_));
                let mut s = scene(reached, &[reached - 1], ending, true);
                s.stack.groups = groups.clone();
                if lost {
                    s.steps[reached - 1].faults[0].consequence = crate::flaw::FlawConsequence::StageLoss;
                }
                let mut p = Playing::new(s, &cfg);
                for (w, h) in [(28, 1), (80, 24), (200, 60)] {
                    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
                    for i in 0..30 {
                        p.at = p.timeline.end * i as f64 / 29.0;
                        terminal.draw(|f| super::super::scene::draw_scene(f, &p, f.area())).unwrap();
                    }
                }
            }
        }
    }
}
