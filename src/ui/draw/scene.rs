//! A moment of a scene (30_ANIMATIONS.md §3): the picture on the left,
//! the steps and what went wrong on the right. Everything here follows
//! from the scene and the time into it.

use super::closeup::{draw_close, draw_pad, Shot};
use super::deploy::draw_deploy;
use super::descent::draw_descent;
use super::docking::draw_docking;
use super::*;
use crate::flaw::FlawConsequence;
use crate::launch::FlightEvent;
use crate::scene::{Scene, SceneEnding, SceneKind};
use crate::ui::Playing;
use ratatui::symbols::Marker;
use ratatui::widgets::canvas::{Canvas, Context, Points};
use ratatui::widgets::Wrap;

/// The picture's own units; the canvas stretches them to the screen.
const WIDTH: f64 = 100.0;
const HEIGHT: f64 = 60.0;
const PAD: (f64, f64) = (12.0, 6.0);

pub(super) fn draw_scene(frame: &mut Frame, playing: &Playing, area: Rect) {
    frame.render_widget(Clear, area);
    let scene = &playing.scene;
    let title = format!(" {} → {} ", scene.vehicle, scene.destination);
    let block = Block::default().borders(Borders::ALL).title(title)
        .title_bottom(Line::from(" [any key] Skip ").right_aligned());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let list_width = (inner.width / 3).clamp(26, 42).min(inner.width);
    let [picture, list] = Layout::horizontal([Constraint::Min(0), Constraint::Length(list_width)]).areas(inner);
    if picture.width >= 20 {
        match &scene.kind {
            SceneKind::Launch => draw_launch(frame, picture, playing),
            SceneKind::Landing(way) => draw_descent(frame, picture, playing, way, false),
            SceneKind::BoosterReturn(way) => draw_descent(frame, picture, playing, way, true),
            SceneKind::Docking { target, at } => draw_docking(frame, picture, playing, target, *at),
            SceneKind::Burn { from } => draw_close(frame, picture, playing, &Moment::of(playing), Some(*from)),
            SceneKind::Deploy { parcels, at } => draw_deploy(frame, picture, playing, parcels, *at),
        }
    }
    let rule = Block::default().borders(Borders::LEFT).border_style(Style::default().fg(Color::DarkGray));
    let text = rule.inner(list);
    frame.render_widget(rule, list);
    frame.render_widget(Paragraph::new(step_list(playing)).wrap(Wrap { trim: false }), text);
}

fn draw_launch(frame: &mut Frame, picture: Rect, playing: &Playing) {
    let now = Moment::of(playing);
    match Shot::of(playing, &now) {
        Shot::Pad => draw_pad(frame, picture, playing, &now),
        Shot::Close => draw_close(frame, picture, playing, &now, None),
        Shot::Climb => frame.render_widget(
            Canvas::default().marker(Marker::Braille)
                .x_bounds([0.0, WIDTH]).y_bounds([0.0, HEIGHT])
                .paint(|ctx| paint_climb(ctx, &now)),
            picture,
        ),
    }
}

/// The steps ticked off so far, the ones to come, and under them the
/// words of whatever has gone wrong.
fn step_list(playing: &Playing) -> Vec<Line<'static>> {
    let (scene, timeline, at) = (&playing.scene, &playing.timeline, playing.at);
    let ended = at >= timeline.ending_start;
    let current = timeline.step_at(at);
    let mut lines = vec![Line::from("")];
    let mut words: Vec<Line<'static>> = Vec::new();
    for (i, step) in scene.steps.iter().enumerate() {
        let struck = timeline.fault_times[i].is_some_and(|t| at >= t);
        let (mark, style) = if struck {
            ("✗", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD))
        } else if ended || current.is_some_and(|c| i < c) {
            ("✓", Style::default().fg(Color::Green))
        } else if current == Some(i) {
            ("▶", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD))
        } else {
            (" ", Style::default().fg(Color::DarkGray))
        };
        lines.push(Line::from(Span::styled(format!("  {mark} {}", step.name), style)));
        if struck {
            for fault in &step.faults {
                words.push(Line::from(""));
                words.push(Line::from(Span::styled(format!(" {}:", fault.source), Style::default().fg(Color::Red))));
                words.push(Line::from(format!(" {} ({})", fault.flaw_description, fault.consequence)));
            }
        }
    }
    for event in &scene.unreached {
        lines.push(hint_line(format!("    {}", event.word())));
    }
    if ended {
        let color = match scene.ending {
            SceneEnding::Good(_) => Color::Green,
            SceneEnding::Hurt(_) | SceneEnding::Held(_) => Color::Yellow,
            SceneEnding::Lost(_) => Color::Red,
        };
        let head = match (&scene.ending, &scene.kind) {
            (SceneEnding::Good(_) | SceneEnding::Held(_), _) => "",
            (SceneEnding::Hurt(_), SceneKind::Launch) => "Partial failure: ",
            (SceneEnding::Lost(_), SceneKind::Launch) => "Launch failure: ",
            (SceneEnding::Hurt(_), SceneKind::Burn { .. }) => "Stranded: ",
            (SceneEnding::Lost(_), SceneKind::Burn { .. }) => "Lost: ",
            (SceneEnding::Lost(_), SceneKind::Deploy { .. }) => "Payload lost: ",
            (SceneEnding::Hurt(_), _) => "Hard landing: ",
            (SceneEnding::Lost(_), _) => "Crashed: ",
        };
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!(" {head}{}", scene.ending.words()), Style::default().fg(color).add_modifier(Modifier::BOLD),
        )));
    }
    lines.extend(words);
    lines
}

/// What the picture shows at one moment.
pub(super) struct Moment {
    pub(super) at: f64,
    /// The same, but no later than when it was destroyed.
    pub(super) then: f64,
    /// How far along the climb the vehicle is, 0 to 1.
    pub(super) climb: f64,
    /// Counts left to ignition.
    pub(super) countdown: Option<u32>,
    /// The engines' strength, 0 when they are out.
    pub(super) flame: f64,
    /// Where along the climb each separation was, and how long ago.
    pub(super) dropped: Vec<(f64, f64)>,
    /// Since the last fault struck.
    pub(super) since_fault: Option<f64>,
    /// Since the vehicle was destroyed.
    pub(super) since_lost: Option<f64>,
    /// Since it fell short with nothing destroyed.
    falling: Option<f64>,
    /// Since the engines lit on the pad.
    pub(super) smoke: Option<f64>,
}

/// How much of the climb a step covers, to the others.
fn climb_share(event: FlightEvent) -> f64 {
    match event {
        FlightEvent::Ignition { group: 0 } => 0.15,
        FlightEvent::MaxQ => 1.2,
        FlightEvent::Burn { .. } => 2.0,
        _ => 0.35,
    }
}

fn is_loss(c: &FlawConsequence) -> bool {
    matches!(c, FlawConsequence::StageLoss)
}

/// What the faults so far have left of the engines' strength, of 1.
pub(super) fn weakened(playing: &Playing) -> f64 {
    let mut left = 1.0;
    for (s, t) in playing.scene.steps.iter().zip(&playing.timeline.fault_times) {
        if t.is_some_and(|t| playing.at >= t) {
            for f in &s.faults {
                match f.consequence {
                    FlawConsequence::EngineLoss => left *= 0.5,
                    FlawConsequence::PerformanceDegradation(_) => left *= 0.75,
                    _ => {}
                }
            }
        }
    }
    left
}

impl Moment {
    pub(super) fn of(playing: &Playing) -> Moment {
        let (scene, timeline, at) = (&playing.scene, &playing.timeline, playing.at);
        let lost_at = scene.steps.iter().zip(&timeline.fault_times)
            .find(|(s, _)| s.faults.iter().any(|f| is_loss(&f.consequence)))
            .and_then(|(_, t)| *t);
        let held = matches!(scene.ending, SceneEnding::Held(_));
        let held_at = held.then(|| timeline.fault_times.iter().flatten().last().copied()).flatten();
        // It gets no further than where it was lost.
        let then = lost_at.map_or(at, |t| at.min(t));

        let climb = match scene.kind {
            _ if held => 0.0,
            // Straight up off a surface, and level out in space.
            SceneKind::Burn { from } => if from.surface().is_some() { 0.0 } else { 1.0 },
            _ => climb_at(scene, playing, then),
        };
        let step = timeline.step_at(then);
        let mut flame = match step.map(|i| scene.steps[i].event) {
            Some(FlightEvent::Ignition { .. }) => 0.7,
            Some(FlightEvent::MaxQ | FlightEvent::Burn { .. }) => 1.0,
            _ => 0.0,
        };
        flame *= weakened(playing);
        if at >= timeline.ending_start || lost_at.is_some_and(|t| at >= t) || held_at.is_some_and(|t| at >= t) {
            flame = 0.0;
        }
        Moment {
            at, then, climb, flame,
            // Three counts, however long that is on the screen.
            countdown: timeline.step_starts.first().filter(|t| **t > at).map(|t| (3.0 * (t - at) / t).ceil() as u32),
            dropped: scene.steps.iter().zip(&timeline.step_starts)
                .filter(|(s, &start)| matches!(s.event, FlightEvent::Separation { .. }) && start <= then)
                .map(|(_, &start)| (climb_at(scene, playing, start), at - start))
                .collect(),
            since_fault: timeline.fault_times.iter().flatten().rfind(|t| **t <= at).map(|t| at - t),
            since_lost: lost_at.filter(|t| *t <= at).map(|t| at - t),
            falling: (matches!(scene.ending, SceneEnding::Lost(_)) && lost_at.is_none() && at >= timeline.ending_start)
                .then_some(at - timeline.ending_start),
            smoke: timeline.step_starts.first().map(|t| at - t).filter(|t| *t >= 0.0),
        }
    }
}

/// How far along the climb a launch is at `at`.
fn climb_at(scene: &Scene, playing: &Playing, at: f64) -> f64 {
    let whole: f64 = scene.steps.iter().map(|s| s.event).chain(scene.unreached.iter().copied()).map(climb_share).sum();
    let Some(i) = playing.timeline.step_at(at) else { return 0.0 };
    let done: f64 = scene.steps[..i].iter().map(|s| climb_share(s.event)).sum();
    (done + climb_share(scene.steps[i].event) * playing.timeline.progress(i, at)) / whole
}

/// The climb's path: straight up off the pad, level at the end. Every
/// launch flies the same one; only the steps along it are its own.
fn path(p: f64) -> (f64, f64) {
    (PAD.0 + 76.0 * p * p, PAD.1 + 45.0 * (1.0 - (1.0 - p) * (1.0 - p)))
}

/// The unit direction of travel at `p`, corrected for a character being
/// twice as high as it is wide.
pub(super) fn heading(p: f64) -> (f64, f64) {
    let (dx, dy) = (152.0 * p, 90.0 * (1.0 - p));
    let n = dx.hypot(dy).max(1e-9);
    (dx / n, dy / n)
}

/// A repeatable scatter: the same for the same `n`, 0 to 1.
pub(super) fn scatter(n: u64) -> f64 {
    let mut x = n.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

pub(super) fn dots(ctx: &mut Context, coords: &[(f64, f64)], color: Color) {
    ctx.draw(&Points { coords, color });
}

fn paint_climb(ctx: &mut Context, now: &Moment) {
    // Stars come out as the air thins, highest first.
    let stars: Vec<(f64, f64)> = (0..60)
        .map(|n| (scatter(n) * WIDTH, 14.0 + scatter(n + 1000) * (HEIGHT - 14.0)))
        .filter(|(_, y)| *y / HEIGHT > 1.15 - now.climb * 1.1)
        .collect();
    dots(ctx, &stars, Color::DarkGray);
    // The ground, falling away at the edges.
    let ground: Vec<(f64, f64)> = (0..400).map(|i| {
        let x = i as f64 / 4.0;
        (x, 4.0 - 3.0 * ((x - 40.0) / 60.0).powi(2))
    }).collect();
    dots(ctx, &ground, Color::Blue);
    // The tower.
    let tower: Vec<(f64, f64)> = (0..16).map(|i| (PAD.0 - 2.5, 4.0 + i as f64 * 0.5)).collect();
    dots(ctx, &tower, Color::Gray);
    ctx.layer();

    // Where it has been.
    let n = (now.climb * 160.0) as usize;
    let trail: Vec<(f64, f64)> = (0..n).map(|i| path(i as f64 / 160.0)).collect();
    dots(ctx, &trail, Color::Gray);

    // Smoke rolls out along the ground and thins.
    if let Some(t) = now.smoke {
        let spread = 14.0 * (1.0 - (-t / 1.5).exp());
        let left = (90.0 * (1.0 - t / 7.0)).max(0.0) as u64;
        let smoke: Vec<(f64, f64)> = (0..left).map(|n| {
            let across = (scatter(n + 50) - 0.5) * 2.0;
            (PAD.0 + across * spread, 4.2 + scatter(n + 150) * 5.0 * (1.0 - across.abs()) * (t / 1.0).min(1.0))
        }).collect();
        dots(ctx, &smoke, Color::White);
    }

    // Spent stages tumble back down and out of sight.
    for &(p, ago) in &now.dropped {
        let (x, y) = path(p);
        let (dx, dy) = heading(p);
        let (x, y) = (x + dx * 5.0 * ago, y + dy * 3.0 * ago - 2.2 * ago * ago);
        if y > 5.0 {
            let turn = ago * 4.0;
            let body: Vec<(f64, f64)> = (-3..=3).map(|k| (x + turn.cos() * k as f64 * 0.5, y + turn.sin() * k as f64 * 0.5)).collect();
            dots(ctx, &body, Color::Gray);
        }
    }

    let (mut x, mut y) = path(now.climb);
    let (dx, dy) = heading(now.climb);
    if let Some(t) = now.falling {
        (x, y) = (x + dx * 5.0 * t, (y + dy * 2.0 * t - 5.0 * t * t).max(4.0));
    }
    // The flame flickers behind it.
    if now.flame > 0.0 {
        let tick = (now.at * 25.0) as u64;
        for (color, count, long) in [(Color::Red, 26.0, 9.0), (Color::Yellow, 18.0, 5.0)] {
            let flame: Vec<(f64, f64)> = (0..(count * now.flame) as u64).map(|n| {
                let back = scatter(tick * 97 + n) * long * now.flame;
                let side = (scatter(tick * 89 + n + 500) - 0.5) * 2.4 * now.flame * (1.0 - back / (long * 1.3));
                (x - dx * back - dy * side, (y - dy * back + dx * side).max(4.0))
            }).collect();
            dots(ctx, &flame, color);
        }
    }
    ctx.layer();

    if let Some(t) = now.since_lost {
        // Debris flies apart, glows, and falls.
        let debris: Vec<(f64, f64)> = (0..70).map(|n| {
            let (angle, speed) = (scatter(n + 300) * std::f64::consts::TAU, 3.0 + scatter(n + 400) * 13.0);
            let out = speed * (1.0 - (-1.8 * t).exp());
            (x + angle.cos() * out + dx * 3.0 * t, y + angle.sin() * out - 1.6 * t * t)
        }).filter(|(_, y)| *y > 4.0).collect();
        dots(ctx, &debris, if t < 0.5 { Color::Yellow } else { Color::Red });
        if t < 0.35 {
            ctx.print(x, y, Span::styled("✸", Style::default().fg(Color::White).add_modifier(Modifier::BOLD)));
        }
    } else {
        let glyph = if dy > 0.92 { "▲" } else if dy > 0.35 { "◥" } else { "▶" };
        ctx.print(x, y, Span::styled(glyph, Style::default().fg(Color::White).add_modifier(Modifier::BOLD)));
        if now.since_fault.is_some_and(|t| t < 1.2 && ((t * 8.0) as u64).is_multiple_of(2)) {
            ctx.print(x + 3.0, y + 2.5, Span::styled("✸", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)));
        }
    }
    if let Some(left) = now.countdown {
        ctx.print(PAD.0 + 10.0, 30.0, Span::styled(
            format!("T-{left}"), Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::scene;
    use ratatui::backend::TestBackend;

    fn at(playing: &mut Playing, t: f64, width: u16, height: u16) -> String {
        playing.at = t;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw_scene(f, playing, f.area())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect()
    }

    /// Steps are ticked as they pass and a fault says itself only once
    /// it has struck. Every moment draws, at any size.
    #[test]
    fn a_launch_tells_its_faults_as_they_strike() {
        let cfg = crate::balance_config::AnimationConfig::default();
        let mut p = Playing::new(scene(5, &[1, 4], SceneEnding::Lost("Engine gone".into()), true), &cfg);
        let faults: Vec<f64> = p.timeline.fault_times.iter().flatten().copied().collect();
        let (ending, end) = (p.timeline.ending_start, p.timeline.end);

        let start = at(&mut p, 0.1, 80, 24);
        assert!(start.contains("T-3") && start.contains("S2 burn"), "{start}");
        for early in [0.1, faults[0] - 0.01] {
            let screen = at(&mut p, early, 80, 24);
            assert!(!screen.contains("Bearing") && !screen.contains('✗'), "{screen}");
        }
        let struck = at(&mut p, faults[0] + 0.05, 80, 24);
        assert!(struck.contains("✗ max-Q") && struck.contains("Bearing seizes"), "{struck}");
        assert!(!struck.contains("Launch failure"), "{struck}");
        assert!(at(&mut p, ending + 0.1, 80, 24).contains("Launch failure"));
        for (w, h) in [(1, 1), (10, 4), (30, 10), (80, 24), (200, 60)] {
            for i in 0..20 {
                at(&mut p, end * i as f64 / 19.0, w, h);
            }
        }
    }

    #[test]
    #[ignore = "prints frames to look at"]
    fn show_frames() {
        let cfg = crate::balance_config::AnimationConfig::default();
        let mut p = Playing::new(scene(6, &[], SceneEnding::Good("On its way to Low Earth Orbit".into()), true), &cfg);
        let last = p.timeline.step_starts.clone();
        for t in [0.5, last[0] + 0.3, last[0] + 0.7, last[1] - 0.1, last[2] + 0.5, last[3] + 0.4, last[4] + 0.4, last[5] + 0.8] {
            println!("t={t}\n{}", at(&mut p, t, 100, 30));
        }
        let mut lost = scene(5, &[4], SceneEnding::Lost("Bearing seizes".into()), true);
        lost.steps[4].faults[0].consequence = FlawConsequence::StageLoss;
        let mut p = Playing::new(lost, &cfg);
        let hit = p.timeline.fault_times[4].unwrap();
        for t in [hit + 0.1, hit + 0.8, p.timeline.ending_start + 0.3] {
            println!("t={t}\n{}", at(&mut p, t, 80, 24));
        }
    }
}
