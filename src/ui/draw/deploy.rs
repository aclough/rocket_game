//! A vehicle letting its payload go (30_ANIMATIONS.md §3.1): satellites
//! drift off its nose and unfold their panels, or on a surface each is
//! let down beside it. One that is lost tumbles away, or falls.

use super::closeup::{paint_flash, pieces, Pose, View};
use super::descent::{paint_ground, paint_passing, paint_standing, placed, widest};
use super::docking::paint_world;
use super::scene::{dots, scatter, Moment};
use super::*;
use crate::location::LocationId;
use crate::scene::{Ground, Parcel, SceneEnding};
use crate::ui::Playing;
use ratatui::widgets::canvas::Context;

/// When the first goes when all is well, out of the time to the ending;
/// a fault strikes as it does.
const FIRST_AT: f64 = 0.35;

/// How long letting one down onto the ground takes, and dropping it.
const LOWER_S: f64 = 1.3;
const DROP_S: f64 = 0.5;

pub(super) fn draw_deploy(frame: &mut Frame, area: Rect, playing: &Playing, parcels: &[Parcel], at: LocationId) {
    let release = Release { playing, parcels, lost: matches!(playing.scene.ending, SceneEnding::Lost(_)) };
    if at.surface().is_some() {
        release.on_the_ground(frame, area);
    } else {
        release.in_space(frame, area, at);
    }
}

struct Release<'a> {
    playing: &'a Playing,
    parcels: &'a [Parcel],
    lost: bool,
}

impl Release<'_> {
    /// How long ago parcel `i` was let go; the last is on top, and first.
    fn since(&self, i: usize) -> Option<f64> {
        let timeline = &self.playing.timeline;
        let first = timeline.fault_times[0].unwrap_or(timeline.ending_start * FIRST_AT);
        let before = (self.parcels.len() - 1 - i) as f64 / self.parcels.len() as f64;
        let since = self.playing.at - first - before * (timeline.ending_start - first);
        (since >= 0.0).then_some(since)
    }

    /// Each parcel's place on the nose, and how long and wide they are.
    fn stacked(&self, dot: f64) -> (Vec<f64>, f64, f64) {
        let mut along = 0.0;
        let starts = self.parcels.iter().map(|p| {
            let start = along;
            along += pieces(&p.stack, 0, dot).1 + dot;
            start
        }).collect();
        (starts, along, self.parcels.iter().map(|p| widest(&p.stack)).fold(0.0, f64::max))
    }

    fn in_space(&self, frame: &mut Frame, area: Rect, at: LocationId) {
        let (scene, now) = (&self.playing.scene, Moment::of(self.playing));
        let (_, long, wide) = self.stacked(0.0);
        // Only the front of a long vehicle: what it lets go is small.
        let view = View::fitting(area, (long * 3.0).max(widest(&scene.stack) * 2.5), (wide * 5.5).max(widest(&scene.stack) * 2.2));
        let dot = view.dot;
        let starts = self.stacked(dot).0;
        let middle = view.height * 0.08;
        let (ours, length) = pieces(&scene.stack, 0, dot);
        let nose = -view.width * 0.22;
        let carrier = Pose { x: nose - length, y: middle, dx: 1.0, dy: 0.0 };
        let ours = placed(ours, carrier);

        view.draw(frame, area, -view.height / 2.0, |ctx| {
            paint_passing(ctx, &view, now.at * dot * 1.5, (1.0, 0.0), 45);
            paint_world(ctx, &view, at, now.at);
            ctx.layer();
            paint_standing(ctx, &ours, dot);
            for (i, parcel) in self.parcels.iter().enumerate() {
                let (all, length) = pieces(&parcel.stack, 0, dot);
                let since = self.since(i);
                let out = since.unwrap_or(0.0) * view.width * 0.17;
                let mut pose = Pose { x: nose + dot + starts[i] + out, y: middle, ..carrier };
                if let Some(t) = since.filter(|_| self.lost) {
                    // Over and over about its own middle.
                    let (x, y) = pose.at(length / 2.0, 0.0);
                    let over = pose.turned(2.4 * t * if i % 2 == 0 { 1.0 } else { -1.0 });
                    pose = Pose { x: x - over.dx * length / 2.0, y: y + 0.25 * out - over.dy * length / 2.0, ..over };
                }
                if parcel.panels && !self.lost {
                    let open = ((since.unwrap_or(0.0) - 0.5) / 0.9).clamp(0.0, 1.0);
                    paint_panels(ctx, pose, length, widest(&parcel.stack).max(2.0 * dot), open, dot);
                }
                paint_standing(ctx, &placed(all, pose), dot);
            }
            let (x, y) = carrier.at(length, 0.0);
            paint_flash(ctx, &now, Pose { x, y, ..carrier }, dot);
        });
    }

    fn on_the_ground(&self, frame: &mut Frame, area: Rect) {
        let (scene, now) = (&self.playing.scene, Moment::of(self.playing));
        let (_, long, _) = self.stacked(0.0);
        let tall = pieces(&scene.stack, 0, 0.0).1;
        let beside: f64 = self.parcels.iter().map(|p| widest(&p.stack) * 1.6).sum();
        let view = View::fitting(area, (widest(&scene.stack) + beside) * 2.4, (tall + long) * 1.3);
        let dot = view.dot;
        let starts = self.stacked(dot).0;
        let (ours, length) = pieces(&scene.stack, 0, dot);
        let half = ours.iter().map(|p| p.across.abs() + p.half_span()).fold(0.0, f64::max);
        let foot = ours.iter().filter(|p| p.along == 0.0).map(|p| p.foot()).fold(0.0, f64::max);
        let carrier = Pose { x: -beside / 2.0, y: foot, dx: 0.0, dy: 1.0 };
        let ours = placed(ours, carrier);

        view.draw(frame, area, -view.height * 0.1, |ctx| {
            let sky: Vec<_> = (0..45).map(|n| (
                (scatter(n) - 0.5) * view.width, view.height * (0.2 + 0.7 * scatter(n + 1000)),
            )).collect();
            dots(ctx, &sky, Color::DarkGray);
            paint_ground(ctx, &view, Ground::Rock, half * 2.0, now.at);
            ctx.layer();
            paint_standing(ctx, &ours, dot);
            // Set down one beyond the other, the first the furthest.
            let mut edge = carrier.x + half + 3.0 * dot;
            for (i, parcel) in self.parcels.iter().enumerate() {
                let (all, _) = pieces(&parcel.stack, 0, dot);
                let wide = widest(&parcel.stack).max(2.0 * dot);
                let slot = edge + wide * 0.8;
                edge += wide * 1.6 + dot;
                let (from, bell) = (foot + length + dot + starts[i], all.iter().map(|p| p.foot()).fold(0.0, f64::max));
                let since = self.since(i);
                // Out over the side, and then down.
                let p = since.map_or(0.0, |t| (t / if self.lost { DROP_S } else { LOWER_S }).min(1.0));
                let (over, down) = ((p / 0.35).min(1.0), ((p - 0.35) / 0.65).max(0.0));
                let y = from + (bell - from) * if self.lost { down * down } else { down };
                let pose = Pose { x: carrier.x + (slot - carrier.x) * over, y, dx: 0.0, dy: 1.0 };
                let pose = pose.turned(if self.lost { -0.5 * down } else { 0.0 });
                if p > 0.0 && p < 1.0 && !self.lost {
                    let n = ((from - y) / dot) as i32;
                    let line: Vec<_> = (0..n).map(|k| (pose.x, from - k as f64 * dot)).collect();
                    dots(ctx, &line, Color::DarkGray);
                }
                paint_standing(ctx, &placed(all, pose), dot);
            }
            let (x, y) = carrier.at(length, 0.0);
            paint_flash(ctx, &now, Pose { x, y, ..carrier }, dot);
        });
    }
}

/// A satellite's two wings, `open` from 0 to 1, in frames of cells.
fn paint_panels(ctx: &mut Context, pose: Pose, length: f64, wide: f64, open: f64, dot: f64) {
    if open <= 0.0 {
        return;
    }
    let (span, chord) = (wide * 1.7 * open, (length * 0.55).max(3.0 * dot));
    let (root, foot) = (wide / 2.0 + dot, (length - chord) / 2.0);
    let (along, out) = ((chord / dot).ceil() as i32, (span / dot).ceil() as i32);
    let mut cells = Vec::new();
    for side in [-1.0, 1.0] {
        for j in 0..=out {
            for k in 0..=along {
                // Every fourth row of dots is a gap between the cells.
                if j % 4 != 3 || k == 0 || k == along {
                    cells.push(pose.at(foot + k as f64 * dot, side * (root + j as f64 * dot)));
                }
            }
        }
    }
    dots(ctx, &cells, Color::LightBlue);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::{burn, deploy};
    use crate::scene::Scene;
    use ratatui::backend::TestBackend;

    fn at(playing: &mut Playing, t: f64, width: u16, height: u16) -> String {
        playing.at = t;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| super::super::scene::draw_scene(f, playing, f.area())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect()
    }

    fn play(scene: Scene) -> Playing {
        Playing::new(scene, &Default::default())
    }

    /// Burns and deploys, in orbit, between the worlds and on a surface,
    /// whole, cut short and with a fault, draw at every moment and size.
    #[test]
    fn burns_and_deploys_can_be_drawn_anywhere() {
        let mut all = Vec::new();
        for place in ["leo", "earth_escape", "l1", "lunar_surface"] {
            all.extend([(false, false), (true, false), (true, true)].map(|(two, loses)| deploy(place, two, loses)));
            for spent in [false, true] {
                all.extend([(9, false, None), (9, true, None), (1, true, Some("Gone")), (2, true, Some("Gone"))]
                    .map(|(reached, faulty, lost)| burn(place, spent, reached, faulty, lost)));
            }
        }
        for scene in all {
            let mut p = play(scene);
            for (w, h) in [(28, 1), (80, 24), (160, 50)] {
                for i in 0..8 {
                    let t = p.timeline.end * i as f64 / 7.0;
                    at(&mut p, t, w, h);
                }
            }
        }
    }

    #[test]
    fn each_says_how_it_ended() {
        let end = |scene| { let mut p = play(scene); let t = p.timeline.end - 0.05; at(&mut p, t, 100, 24) };
        assert!(end(deploy("leo", true, false)).contains("Payload released"));
        assert!(end(deploy("lunar_surface", true, false)).contains("Payload set down"));
        assert!(end(deploy("leo", false, true)).contains("Payload lost: Clamp band"));
        assert!(end(burn("leo", true, 9, false, None)).contains("Burn complete"));
        assert!(end(burn("leo", true, 2, true, Some("Gone"))).contains("Lost: Gone"));
        let mut stranded = burn("leo", true, 9, true, None);
        stranded.ending = SceneEnding::Hurt("not enough left".into());
        assert!(end(stranded).contains("Stranded: not enough left"));
    }

    #[test]
    #[ignore = "prints frames to look at"]
    fn show_in_space() {
        for (name, scene, times) in [
            ("deploy", deploy("leo", true, false), vec![0.5, 1.6, 2.6, 3.8]),
            ("deploy one", deploy("leo", false, false), vec![1.8, 3.0]),
            ("deploy lost", deploy("leo", false, true), vec![1.3, 2.3]),
            ("deploy moon", deploy("lunar_surface", true, false), vec![0.5, 1.5, 2.3, 3.8]),
            ("burn", burn("leo", true, 9, false, None), vec![0.5, 1.0, 2.2]),
            ("burn moon", burn("lunar_surface", true, 9, false, None), vec![0.1, 0.6, 1.1, 1.6, 2.2]),
        ] {
            let mut p = play(scene);
            for t in times {
                println!("## {name} t={t:.2}\n{}", at(&mut p, t, 84, 22));
            }
        }
    }
}
