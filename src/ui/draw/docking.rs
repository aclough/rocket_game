//! Two craft meeting (30_ANIMATIONS.md §3.1). In space they close nose to
//! nose over whatever they are circling; on a surface one hops across to
//! stand beside the other. A fault never stops it: the craft doing the
//! docking is thrown back and comes in again, which is where the delta-v
//! goes.

use super::closeup::{paint_flames, paint_flash, pieces, Piece, Pose, View};
use super::descent::{paint_ground, paint_passing, paint_standing, placed, widest};
use super::scene::{dots, scatter, Moment};
use super::*;
use crate::location::{LocationId, LocationType};
use crate::scene::{Ground, Stack};
use crate::ui::Playing;
use ratatui::widgets::canvas::Context;

/// How far apart they are as each step begins, and after the last, of
/// the picture's reach.
const GAPS: [f64; 4] = [0.9, 0.35, 0.07, 0.0];

/// How far a fault throws it back.
const THROWN_TO: f64 = 0.4;

/// Where in the last step they touch, out of 1.
const TOUCH: f64 = 0.5;

fn eased(from: f64, to: f64, p: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    from + (to - from) * p * p * (3.0 - 2.0 * p)
}

/// How far apart the two are at a moment, and how long since a fault
/// threw them apart, while it is still on its way back from there.
fn closing(playing: &Playing) -> (f64, Option<f64>) {
    let (timeline, at) = (&playing.timeline, playing.at);
    let Some(i) = timeline.step_at(at).filter(|_| at < timeline.ending_start) else { return (0.0, None) };
    let last = i + 1 == timeline.step_starts.len();
    let (from, to) = (GAPS[i.min(2)], GAPS[i.min(2) + 1]);
    let Some(hit) = timeline.fault_times[i] else {
        return (eased(from, to, timeline.progress(i, at) / if last { TOUCH } else { 1.0 }), None);
    };
    let back = hit + timeline.fault_s * playing.scene.steps[i].faults.len() as f64;
    let start = timeline.step_starts[i];
    let end = timeline.step_starts.get(i + 1).copied().unwrap_or(timeline.ending_start);
    // All but touching when it strikes.
    let near = to * 0.4;
    if at < hit {
        (eased(from, near, (at - start) / (hit - start)), None)
    } else if at < back {
        // Quickly off, and slowing.
        let p = (at - hit) / (back - hit);
        (near + (THROWN_TO - near) * (1.0 - (1.0 - p).powi(2)), Some(at - hit))
    } else {
        (eased(THROWN_TO, to, (at - back) / (end - back)), None)
    }
}

pub(super) fn draw_docking(frame: &mut Frame, area: Rect, playing: &Playing, target: &Stack, at: LocationId) {
    let now = Moment::of(playing);
    let meeting = Meeting { now: &now, target, at };
    match at.location().location_type {
        LocationType::Surface(_) => meeting.on_the_ground(frame, area, playing),
        _ => meeting.in_space(frame, area, playing),
    }
}

struct Meeting<'a> {
    now: &'a Moment,
    target: &'a Stack,
    at: LocationId,
}

impl Meeting<'_> {
    fn in_space(&self, frame: &mut Frame, area: Rect, playing: &Playing) {
        let (stack, now) = (&playing.scene.stack, self.now);
        let both = pieces(stack, 0, 0.0).1 + pieces(self.target, 0, 0.0).1;
        let across = widest(stack).max(widest(self.target));
        let view = View::fitting(area, both * 1.35, (across * 3.0).max(both * 0.3));
        let dot = view.dot;
        let ((ours, long), (theirs, other)) = (pieces(stack, 0, dot), pieces(self.target, 0, dot));
        let (gap, thrown) = closing(playing);

        // Docked, the pair is in the middle of the picture.
        let meet = (long - other) / 2.0;
        let middle = view.height * 0.08;
        let away = gap * (view.width / 2.0 + meet);
        let waiting = Pose { x: meet + other, y: middle, dx: -1.0, dy: 0.0 };
        let tilt = thrown.map_or(0.0, |t| 0.16 * (t * 4.0).sin() * (-t).exp());
        let coming = Pose { x: meet - long - away, y: middle - away * 0.2, dx: 1.0, dy: 0.0 }.turned(tilt);
        let wide = widest(stack).max(2.0 * dot);
        let (ours, theirs) = (placed(ours, coming), placed(theirs, waiting));

        view.draw(frame, area, -view.height / 2.0, |ctx| {
            paint_passing(ctx, &view, now.at * dot * 1.5, (1.0, 0.0), 45);
            paint_world(ctx, &view, self.at, now.at);
            ctx.layer();
            paint_standing(ctx, &theirs, dot);
            // Small jets brake it on the way in, and hold it when it has
            // been thrown back.
            let jets = match thrown {
                Some(t) => t < 0.9,
                None => gap > 0.0 && ((now.at / 0.35) as u64).is_multiple_of(2),
            };
            if jets {
                let forward = if thrown.is_some() { -1.0 } else { 1.0 };
                paint_jets(ctx, coming, long * 0.8, wide, forward, now.at, dot);
            }
            paint_standing(ctx, &ours, dot);
            let (x, y) = coming.at(long, 0.0);
            paint_flash(ctx, now, Pose { x, y, ..coming }, dot);
            self.paint_latched(ctx, playing, (meet, middle), across.max(4.0 * dot), dot);
        });
    }

    /// Side by side, both upright, one hopping over on its engines.
    fn on_the_ground(&self, frame: &mut Frame, area: Rect, playing: &Playing) {
        let (stack, now) = (&playing.scene.stack, self.now);
        let tall = pieces(stack, 0, 0.0).1.max(pieces(self.target, 0, 0.0).1);
        let across = widest(stack) + widest(self.target);
        let view = View::fitting(area, (across * 3.0).max(tall * 1.5), tall * 1.6);
        let dot = view.dot;
        let ((ours, long), (theirs, other)) = (pieces(stack, 0, dot), pieces(self.target, 0, dot));
        let (gap, thrown) = closing(playing);

        let half = |all: &[Piece]| all.iter().map(|p| p.across.abs() + p.half_span()).fold(0.0, f64::max);
        let foot = |all: &[Piece]| all.iter().filter(|p| p.along == 0.0).map(|p| p.foot()).fold(0.0, f64::max);
        let (near, far) = (half(&ours), half(&theirs));
        let meet = near - far;
        let waiting = Pose { x: meet + far, y: foot(&theirs), dx: 0.0, dy: 1.0 };
        let up = tall * 0.25 * (gap / GAPS[1]).min(1.0);
        let tilt = thrown.map_or(0.0, |t| 0.12 * (t * 4.0).sin() * (-t).exp());
        let coming = Pose {
            x: meet - near - gap * (view.width / 2.0 + meet), y: foot(&ours) + up, dx: 0.0, dy: 1.0,
        }.turned(tilt);
        let foot = foot(&theirs);
        let (ours, theirs) = (placed(ours, coming), placed(theirs, waiting));

        view.draw(frame, area, -view.height * 0.1, |ctx| {
            let sky: Vec<_> = (0..45).map(|n| (
                (scatter(n) - 0.5) * view.width, view.height * (0.2 + 0.7 * scatter(n + 1000)),
            )).collect();
            dots(ctx, &sky, Color::DarkGray);
            paint_ground(ctx, &view, Ground::Rock, across, now.at);
            ctx.layer();
            paint_standing(ctx, &theirs, dot);
            if gap > 0.0 {
                paint_flames(ctx, &ours, now.at, 0.5, true, dot);
                ctx.layer();
            }
            paint_standing(ctx, &ours, dot);
            let high = long.min(other) * 0.7;
            let (x, y) = coming.at(high, near);
            paint_flash(ctx, now, Pose { x, y, ..coming }, dot);
            self.paint_latched(ctx, playing, (meet, foot + high), (near + far).max(4.0 * dot), dot);
        });
    }

    /// A ring of light where the two have just latched on.
    fn paint_latched(&self, ctx: &mut Context, playing: &Playing, (x, y): (f64, f64), across: f64, dot: f64) {
        let timeline = &playing.timeline;
        let Some(&start) = timeline.step_starts.last() else { return };
        let since = playing.at - (start + (timeline.ending_start - start) * TOUCH);
        if !(0.0..0.6).contains(&since) {
            return;
        }
        ctx.layer();
        let r = across * (0.5 + since * 0.9) + dot;
        let ring: Vec<_> = (0..90).map(|k| k as f64 / 90.0 * std::f64::consts::TAU).map(|a| (x + r * a.cos(), y + r * a.sin())).collect();
        dots(ctx, &ring, if since < 0.3 { Color::LightGreen } else { Color::Green });
    }
}

/// Puffs from either side of a craft's jets, `along` it from its tail,
/// thrown forwards (1) or back (-1).
fn paint_jets(ctx: &mut Context, pose: Pose, along: f64, wide: f64, forward: f64, at: f64, dot: f64) {
    let tick = (at * 25.0) as u64;
    let long = (wide * 1.5).max(8.0 * dot);
    let puffs: Vec<_> = (0..36).map(|n| {
        let side = if n % 2 == 0 { 1.0 } else { -1.0 };
        let out = scatter(tick * 61 + n);
        pose.at(along + forward * out * long, side * (wide / 2.0 + dot + out * long * (0.15 + 0.35 * scatter(tick * 67 + n + 300))))
    }).collect();
    dots(ctx, &puffs, Color::Cyan);
}

/// The edge of the world they circle, turning under them: nothing out
/// between the worlds.
pub(super) fn paint_world(ctx: &mut Context, view: &View, at: LocationId, now: f64) {
    let place = at.location();
    if !matches!(place.location_type, LocationType::Orbit) || place.parent_body == "sun" {
        return;
    }
    let color = match place.parent_body {
        "earth" => Color::Blue,
        "mars" => Color::Red,
        "venus" => Color::Yellow,
        _ => Color::Gray,
    };
    let (w, h) = (view.width, view.height);
    let edge = |x: f64| -h * 0.24 - h * 0.16 * (x / (w / 2.0)).powi(2);
    let limb: Vec<_> = (0..=(w / view.dot) as i32).map(|i| i as f64 * view.dot - w / 2.0).map(|x| (x, edge(x))).collect();
    dots(ctx, &limb, color);
    // What is on it, going by.
    let marks: Vec<_> = (0..220).map(|n| {
        let x = (scatter(n + 60) * w - now * w * 0.02).rem_euclid(w) - w / 2.0;
        (x, edge(x) - scatter(n + 160) * h * 0.3)
    }).collect();
    dots(ctx, &marks, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::docking;
    use ratatui::backend::TestBackend;

    fn at(playing: &mut Playing, t: f64, width: u16, height: u16) -> String {
        playing.at = t;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| super::super::scene::draw_scene(f, playing, f.area())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect()
    }

    fn play(place: &str, faults: usize, full: bool) -> Playing {
        Playing::new(docking(place, faults, full), &Default::default())
    }

    /// They close without a jump, a fault throws them apart and is told
    /// only then, and they are together before it is over.
    #[test]
    fn a_fault_throws_them_apart_and_they_dock_all_the_same() {
        for faults in [0, 1, 2] {
            let mut p = play("leo", faults, true);
            let steps = 2000;
            let gaps: Vec<f64> = (0..=steps).map(|i| {
                p.at = p.timeline.end * i as f64 / steps as f64;
                closing(&p).0
            }).collect();
            assert!(gaps.windows(2).all(|g| (g[0] - g[1]).abs() < 0.01), "{faults} faults: a jump");
            assert!(gaps[0] > 0.5 && gaps[steps] == 0.0);
            assert_eq!(gaps.windows(2).any(|g| g[1] > g[0] + 1e-9), faults > 0, "thrown back by a fault alone");
            if let Some(hit) = p.timeline.fault_times[1] {
                assert!(!at(&mut p, hit - 0.05, 80, 24).contains("rebounds"));
                let struck = at(&mut p, hit + 0.05, 80, 24);
                assert!(struck.contains("✗ final approach") && struck.contains("rebounds"), "{struck}");
            }
            let end = p.timeline.end;
            assert!(at(&mut p, end - 0.1, 80, 24).contains("Docked with CSM 1"));
        }
    }

    /// In orbit, out between the worlds and on the ground, at any size.
    #[test]
    fn a_docking_can_be_drawn_anywhere() {
        let sizes = [(28, 1), (80, 24), (160, 50)];
        let one_of_each = ["leo", "earth_escape", "l1", "lunar_surface"];
        for place in crate::location::DELTA_V_MAP.locations() {
            let sizes = if one_of_each.contains(&place.id) { &sizes[..] } else { &sizes[1..2] };
            for (faults, full) in [(0, false), (2, true)] {
                let mut p = play(place.id, faults, full);
                for &(w, h) in sizes {
                    for i in 0..8 {
                        let t = p.timeline.end * i as f64 / 7.0;
                        at(&mut p, t, w, h);
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "prints frames to look at"]
    fn show_dockings() {
        for (place, faults) in [("leo", 1), ("lunar_surface", 1)] {
            let mut p = play(place, faults, true);
            let (s, hit) = (p.timeline.step_starts.clone(), p.timeline.fault_times[1].unwrap());
            for t in [0.3, s[1] - 0.3, hit - 0.05, hit + 0.15, hit + 1.2, s[2] - 0.1, s[2] + 1.1, p.timeline.ending_start + 0.5] {
                println!("{place} t={t:.2}\n{}", at(&mut p, t, 90, 24));
            }
        }
    }
}
