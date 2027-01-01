//! Coming down (30_ANIMATIONS.md §3.1): a vehicle landing on a surface,
//! or a flyback booster on its way home. It is followed through the entry
//! and the descent, and the ground holds still for the touchdown. What it
//! comes down with is what it has: a shield, a canopy, a burn, legs.

use super::closeup::{group_color, paint_breakup, paint_flames, paint_flash, pieces, Piece, Pose, View};
use super::scene::{dots, scatter, weakened, Moment};
use super::*;
use crate::flaw::{FlawConsequence, FlawPhase};
use crate::scene::{Ground, SceneEnding, WayDown};
use crate::ui::Playing;
use ratatui::widgets::canvas::Context;

/// How long one that comes down too fast takes to hit the ground, after
/// the step that doomed it.
const FALL_S: f64 = 0.5;

/// Where the last step's touchdown is, out of 1.
const TOUCHDOWN: f64 = 0.8;

pub(super) fn draw_descent(frame: &mut Frame, area: Rect, playing: &Playing, way: &WayDown, booster: bool) {
    let (scene, timeline) = (&playing.scene, &playing.timeline);
    let now = Moment::of(playing);
    let Some(i) = timeline.step_at(now.then) else { return };
    let (phase, p) = (scene.steps[i].event.phase(), timeline.progress(i, now.then));
    let lost = matches!(scene.ending, SceneEnding::Lost(_));
    let ended = (playing.at >= timeline.ending_start).then_some(playing.at - timeline.ending_start);
    // Lost with nothing destroyed yet: it burns up where it is, or falls.
    let doomed = ended.filter(|_| lost && now.since_lost.is_none());
    // An engine lost on the way to a crash was the last one it needed.
    let stopped = lost && scene.steps.iter().zip(&timeline.fault_times).any(|(s, t)| {
        t.is_some_and(|t| playing.at >= t) && s.faults.iter().any(|f| matches!(f.consequence, FlawConsequence::EngineLoss))
    });
    let push = if stopped { 0.0 } else { weakened(playing) };

    match phase {
        FlawPhase::Entry => {
            let shot = Following { p, wreck: now.since_lost.or(doomed), way, booster, push };
            shot.entry(frame, area, playing, &now);
        }
        FlawPhase::Descent if doomed.is_none() => {
            let shot = Following { p, wreck: now.since_lost, way, booster, push };
            shot.descent(frame, area, playing, &now);
        }
        _ => draw_touchdown(frame, area, playing, &now, way, &Touchdown {
            p, doomed, push, falls: phase == FlawPhase::Descent, lost,
        }),
    }
}

/// The picture following it down.
struct Following<'a> {
    /// How far through the step.
    p: f64,
    /// Since it came apart.
    wreck: Option<f64>,
    way: &'a WayDown,
    booster: bool,
    /// What the engines have left, of 1.
    push: f64,
}

impl Following<'_> {
    /// Meeting the air tail first, or a booster turning round to.
    fn entry(&self, frame: &mut Frame, area: Rect, playing: &Playing, now: &Moment) {
        let length = pieces(&playing.scene.stack, 0, 0.0).1;
        let across = widest(&playing.scene.stack);
        let size = length.max(across);
        let view = View::fitting(area, size * 2.4, size * 2.0);
        let (all, length) = pieces(&playing.scene.stack, 0, view.dot);
        // Down and to the right, tail first.
        let nose = Pose { x: 0.0, y: 0.0, dx: -0.8, dy: 0.6 };
        let turning = if self.booster { (1.0 - self.p / 0.5).clamp(0.0, 1.0) } else { 0.0 };
        let aim = nose.turned(-turning * 1.9);
        let pose = Pose { x: -aim.dx * length / 2.0, y: -aim.dy * length / 2.0, ..aim };
        let standing = placed(all, pose);
        let heat = (self.p * std::f64::consts::PI).sin().max(0.25);
        let tick = (now.at * 25.0) as u64;

        view.draw(frame, area, -view.height / 2.0, |ctx| {
            paint_passing(ctx, &view, now.then * size * 0.8, (0.8, -0.6), 40);
            if let Some(t) = self.wreck {
                paint_breakup(ctx, &standing, first_group(&standing), t, view.dot, false);
                return;
            }
            if self.booster {
                if self.p > 0.55 && self.way.burn && self.push > 0.0 {
                    paint_flames(ctx, &standing, now.at, 0.8 * self.push, false, view.dot);
                }
            } else {
                // The air glows ahead of it and streams back past it.
                let wide = across.max(4.0 * view.dot) * 0.75;
                let glow = |n: u64, from: f64, to: f64| {
                    let u = (scatter(tick * 31 + n) - 0.5) * 2.0;
                    let bow = -wide * 0.7 * (1.0 - u * u);
                    pose.at(bow + (from + (to - from) * scatter(tick * 37 + n + 400).powi(2)) * heat, u * wide)
                };
                let wake: Vec<_> = (0..(170.0 * heat) as u64).map(|n| glow(n, 0.0, length + wide * 3.0)).collect();
                let bow: Vec<_> = (0..(120.0 * heat) as u64).map(|n| glow(n + 5000, 0.0, wide * 0.4)).collect();
                dots(ctx, &wake, Color::Red);
                ctx.layer();
                dots(ctx, &bow, Color::Yellow);
            }
            ctx.layer();
            paint_standing(ctx, &standing, view.dot);
            paint_flash(ctx, now, pose, view.dot);
        });
    }

    /// Under its canopy, or braking on its engines.
    fn descent(&self, frame: &mut Frame, area: Rect, playing: &Playing, now: &Moment) {
        let stack = &playing.scene.stack;
        let length = pieces(stack, 0, 0.0).1;
        let size = length.max(widest(stack));
        let high = if self.way.canopy { size * 4.6 } else { size * 2.2 };
        let view = View::fitting(area, size * 2.0, high);
        let (all, length) = pieces(stack, 0, view.dot);
        // Without air it brakes along its path and tips upright.
        let lean = if self.way.air { 0.05 * (now.then * 2.5).sin() } else { 1.0 * (1.0 - self.p) };
        let up = Pose { x: 0.0, y: 0.0, dx: 0.0, dy: 1.0 }.turned(lean);
        let low = if self.way.canopy { size * 0.9 } else { high * 0.5 };
        let pose = Pose { x: -up.dx * length / 2.0, y: low - up.dy * length / 2.0, ..up };
        let standing = placed(all, pose);

        view.draw(frame, area, 0.0, |ctx| {
            let by = now.then * size * if self.way.canopy { 0.7 } else { 1.4 };
            paint_passing_from(ctx, &view, by, (0.6 * (1.0 - self.p), -1.0), 40);
            if let Some(t) = self.wreck {
                paint_breakup(ctx, &standing, first_group(&standing), t, view.dot, false);
                return;
            }
            if self.way.canopy {
                paint_canopy(ctx, pose, length, size, (self.p / 0.3).min(1.0), view.dot);
            } else if self.way.burn && self.push > 0.0 && (!self.way.air || self.p > 0.6) {
                paint_flames(ctx, &standing, now.at, 0.8 * self.push, false, view.dot);
            }
            ctx.layer();
            paint_standing(ctx, &standing, view.dot);
            paint_flash(ctx, now, pose, view.dot);
        });
    }
}

/// The last step, or the fall of one that cannot land.
struct Touchdown {
    p: f64,
    doomed: Option<f64>,
    push: f64,
    /// It never got as far as this step, and drops out of the last one.
    falls: bool,
    lost: bool,
}

fn draw_touchdown(frame: &mut Frame, area: Rect, playing: &Playing, now: &Moment, way: &WayDown, down: &Touchdown) {
    let stack = &playing.scene.stack;
    let length = pieces(stack, 0, 0.0).1;
    let across = widest(stack);
    let size = length.max(across);
    let view = View::fitting(area, size * 3.0, if way.canopy && !way.burn { size * 5.0 } else { size * 2.8 });
    let dot = view.dot;
    let (mut all, length) = pieces(stack, 0, dot);
    // A bare lander's legs are out all the time; any other lets them
    // down here.
    let splayed = all.iter().any(|p| p.splayed());
    let lowers = way.legs && !splayed;
    if lowers {
        all.iter_mut().for_each(|p| p.legs = false);
    }
    let bell = all.iter().filter(|p| p.along == 0.0).map(|p| p.foot()).fold(0.0, f64::max);
    let rest = if way.ground == Ground::Sea { -length * 0.25 } else { bell.max(if lowers { (across * 0.45).max(size * 0.06) } else { 0.0 }) + dot };

    let from = view.height * 0.55;
    let fell = down.doomed.map(|t| t - if down.falls { FALL_S } else { 0.0 });
    let high = if down.falls {
        1.0 - (down.doomed.unwrap_or(0.0) / FALL_S).min(1.0).powi(2)
    } else if down.lost {
        1.0 - down.p * down.p
    } else {
        (1.0 - down.p / TOUCHDOWN).max(0.0).powi(2)
    };
    let landed = high <= 0.0;
    let hard = matches!(playing.scene.ending, SceneEnding::Hurt(_)) && landed;
    let pose = Pose { x: 0.0, y: rest + high * from, dx: 0.0, dy: 1.0 }.turned(if hard { 0.12 } else { 0.0 });
    let standing = placed(all, pose);
    let burning = way.burn && !landed && !down.falls && down.push > 0.0;

    view.draw(frame, area, -view.height * 0.1, |ctx| {
        if !way.air {
            let stars: Vec<_> = (0..45).map(|n| (
                (scatter(n) - 0.5) * view.width, view.height * (0.2 + 0.7 * scatter(n + 1000)),
            )).collect();
            dots(ctx, &stars, Color::DarkGray);
        }
        paint_ground(ctx, &view, way.ground, across, now.at);
        ctx.layer();

        let wreck = now.since_lost.or(fell.filter(|t| *t >= 0.0 && down.lost));
        if let Some(t) = wreck {
            paint_breakup(ctx, &standing, first_group(&standing), t, dot, true);
            return;
        }
        // One that lands on its engines has cut its canopy loose.
        if way.canopy && !way.burn {
            let open = if landed { (1.0 - (down.p - TOUCHDOWN) / (1.0 - TOUCHDOWN)).clamp(0.0, 1.0) } else { 1.0 };
            if open > 0.0 {
                paint_canopy(ctx, pose, length * if landed { open } else { 1.0 }, size, open, dot);
            }
        }
        if burning {
            paint_flames(ctx, &standing, now.at, 0.8 * down.push, true, dot);
        }
        // What the burn kicks up near the ground, and a splash.
        let stirred = (1.0 - high * 3.0).max(0.0) * if landed { 1.0 - (down.p - TOUCHDOWN) / (1.0 - TOUCHDOWN) } else { 1.0 };
        let (kicks, color) = match way.ground {
            Ground::Sea => (landed, Color::White),
            _ => (way.burn && !down.falls, Color::Gray),
        };
        if kicks && stirred > 0.0 {
            let dust: Vec<_> = (0..(150.0 * stirred) as u64).map(|n| {
                let u = (scatter(n + 50) - 0.5) * 2.0;
                (u * size * 1.2 * (0.4 + 0.6 * stirred), scatter(n + 150).powi(2) * size * 0.3 * (1.0 - u * u))
            }).collect();
            dots(ctx, &dust, color);
        }
        ctx.layer();
        if lowers {
            let top = (across * 0.4).max(size * 0.1).min(length * 0.4);
            let out = (across * 0.5).max(size * 0.12);
            let legs: Vec<_> = [-1.0, 1.0].into_iter().flat_map(|side| {
                (0..24).map(move |k| k as f64 / 24.0).map(move |k| pose.at(top - k * (top + rest - dot), side * (across * 0.5 + out * k)))
            }).collect();
            dots(ctx, &legs, Color::Gray);
        }
        paint_standing(ctx, &standing, dot);
        if way.ground == Ground::Sea {
            // It floats, with its foot under water.
            ctx.layer();
            paint_ground(ctx, &view, way.ground, across, now.at);
        }
        paint_flash(ctx, now, pose, dot);
    });
}

pub(super) fn widest(stack: &crate::scene::Stack) -> f64 {
    stack.groups.iter().flatten().map(|s| s.span_m()).fold(0.0, f64::max)
}

pub(super) fn placed(all: Vec<Piece>, pose: Pose) -> Vec<(Piece, Pose)> {
    all.into_iter().map(|p| { let at = pose.of(&p); (p, at) }).collect()
}

fn first_group(all: &[(Piece, Pose)]) -> usize {
    all.first().map_or(0, |(p, _)| p.group())
}

pub(super) fn paint_standing(ctx: &mut Context, all: &[(Piece, Pose)], dot: f64) {
    for (p, at) in all {
        p.paint(ctx, *at, dot, group_color(p.group()));
    }
}

/// Specks going by, for one that has moved `by` along `along`, in a
/// picture centred on 0.
pub(super) fn paint_passing(ctx: &mut Context, view: &View, by: f64, along: (f64, f64), count: u64) {
    let (w, h) = (view.width, view.height);
    let specks: Vec<_> = (0..count).map(|n| (
        (scatter(n) * w - along.0 * by).rem_euclid(w) - w / 2.0,
        (scatter(n + 1000) * h - along.1 * by).rem_euclid(h) - h / 2.0,
    )).collect();
    dots(ctx, &specks, Color::DarkGray);
}

/// The same in a picture that stands on 0.
fn paint_passing_from(ctx: &mut Context, view: &View, by: f64, along: (f64, f64), count: u64) {
    let (w, h) = (view.width, view.height);
    let specks: Vec<_> = (0..count).map(|n| (
        (scatter(n) * w - along.0 * by).rem_euclid(w) - w / 2.0,
        (scatter(n + 1000) * h - along.1 * by).rem_euclid(h),
    )).collect();
    dots(ctx, &specks, Color::DarkGray);
}

/// A canopy above it on its lines, `open` from 0 to 1.
fn paint_canopy(ctx: &mut Context, pose: Pose, length: f64, size: f64, open: f64, dot: f64) {
    let (wide, foot) = (size * 1.1 * open.max(0.15), length + size * 1.5);
    let mut dome = Vec::new();
    let mut lines = Vec::new();
    let steps = (wide * 2.0 / (dot * 0.5)).ceil().max(1.0) as i32;
    for k in 0..=steps {
        let u = k as f64 / steps as f64 * 2.0 - 1.0;
        let top = size * 0.8 * (1.0 - u * u).max(0.0).sqrt();
        dome.extend([pose.at(foot + top, u * wide), pose.at(foot + top - dot, u * wide)]);
        // Its hem, gathered between the lines.
        dome.push(pose.at(foot + size * 0.12 * (u * 9.0).sin().abs() * (1.0 - u * u), u * wide));
    }
    for end in [-1.0, -0.4, 0.4, 1.0] {
        let n = ((foot - length) / dot).ceil().max(1.0) as i32;
        lines.extend((0..=n).map(|k| {
            let f = k as f64 / n as f64;
            pose.at(length + (foot - length) * f, end * wide * f)
        }));
    }
    dots(ctx, &lines, Color::DarkGray);
    dots(ctx, &dome, Color::LightRed);
}

pub(super) fn paint_ground(ctx: &mut Context, view: &View, ground: Ground, across: f64, at: f64) {
    let (w, dot) = (view.width, view.dot);
    let n = (w / dot) as i32;
    let line = |y: &dyn Fn(f64) -> f64| (0..=n).map(|i| { let x = i as f64 * dot - w / 2.0; (x, y(x)) }).collect::<Vec<_>>();
    let sea = |x: f64| ((x / (dot * 9.0) + at * 1.5).sin() - 1.0) * dot;
    match ground {
        Ground::Rock => {
            dots(ctx, &line(&|_| -dot), Color::Gray);
            // Stones, and the soil under them.
            let soil: Vec<_> = (0..(n as u64 * 2)).map(|k| (
                (scatter(k + 60) - 0.5) * w, -dot * 2.0 - scatter(k + 160) * view.height * 0.09,
            )).collect();
            dots(ctx, &soil, Color::DarkGray);
        }
        Ground::Sea => dots(ctx, &line(&sea), Color::Blue),
        Ground::Pad => {
            dots(ctx, &line(&|_| -dot * 3.0), Color::DarkGray);
            let wide = (across * 3.0).max(12.0 * dot);
            let slab: Vec<_> = line(&|_| -dot).into_iter().filter(|(x, _)| x.abs() < wide).flat_map(|(x, y)| [(x, y), (x, y - dot)]).collect();
            dots(ctx, &slab, Color::White);
        }
        Ground::Ship => {
            let wide = (across * 3.0).max(12.0 * dot);
            let deep = 5.0 * dot;
            dots(ctx, &line(&|x| sea(x) - deep * 0.6).into_iter().filter(|(x, _)| x.abs() > wide * 0.95).collect::<Vec<_>>(), Color::Blue);
            let mut hull = Vec::new();
            for k in 0..=5 {
                let y = -dot * (1 + k) as f64;
                let half = wide * (1.0 - 0.03 * k as f64);
                hull.extend(line(&|_| y).into_iter().filter(|(x, _)| x.abs() < half));
            }
            dots(ctx, &hull, Color::Gray);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::{descent, ways};
    use crate::scene::SceneKind;
    use ratatui::backend::TestBackend;

    fn at(playing: &mut Playing, t: f64, width: u16, height: u16) -> String {
        playing.at = t;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| super::super::scene::draw_scene(f, playing, f.area())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect()
    }

    fn cfg() -> crate::balance_config::AnimationConfig {
        Default::default()
    }

    /// Every way down draws at every moment, at any size, however far it
    /// got and whatever stopped it.
    #[test]
    fn every_way_down_can_be_drawn() {
        for (kind, stack) in ways() {
            let steps = descent(kind.clone(), stack.clone(), 9, false, SceneEnding::Good("Down".into())).steps.len();
            for reached in 1..=steps {
                for faulty in [false, true] {
                    for ending in [SceneEnding::Good("Down".into()), SceneEnding::Hurt("Hard".into()), SceneEnding::Lost("Gone".into())] {
                        let mut p = Playing::new(descent(kind.clone(), stack.clone(), reached, faulty, ending), &cfg());
                        for (w, h) in [(28, 1), (80, 24), (160, 50)] {
                            for i in 0..12 {
                                let t = p.timeline.end * i as f64 / 11.0;
                                at(&mut p, t, w, h);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_crash_says_so_when_it_is_over() {
        let (kind, stack) = ways().remove(0);
        assert!(matches!(kind, SceneKind::BoosterReturn(_)));
        let mut p = Playing::new(descent(kind, stack, 2, true, SceneEnding::Lost("No engine left".into())), &cfg());
        let (hit, over) = (p.timeline.fault_times[1].unwrap(), p.timeline.ending_start);
        assert!(!at(&mut p, hit - 0.05, 80, 24).contains("Bearing"));
        let struck = at(&mut p, hit + 0.05, 80, 24);
        assert!(struck.contains("✗ booster descent") && !struck.contains("Crashed"), "{struck}");
        assert!(at(&mut p, over + 0.1, 80, 24).contains("Crashed: No engine left"));
    }

    #[test]
    #[ignore = "prints frames to look at"]
    fn show_descents() {
        let good = || SceneEnding::Good("Down".into());
        for (kind, stack) in ways() {
            let mut p = Playing::new(descent(kind.clone(), stack.clone(), 9, false, good()), &cfg());
            println!("######## {kind:?}");
            let s = p.timeline.step_starts.clone();
            let last = *s.last().unwrap();
            let mut times: Vec<f64> = s[..s.len() - 1].iter().map(|t| t + 1.4).collect();
            times.extend([last + 0.6, last + 1.6, p.timeline.ending_start + 0.3]);
            for t in times {
                println!("t={t:.2}\n{}", at(&mut p, t, 84, 24));
            }
        }
        let (kind, stack) = ways().remove(0);
        let mut p = Playing::new(descent(kind, stack, 2, false, SceneEnding::Lost("No engine left".into())), &cfg());
        for dt in [0.3, 0.6, 1.2] {
            let t = p.timeline.ending_start + dt;
            println!("crash t={t:.2}\n{}", at(&mut p, t, 84, 24));
        }
    }
}
