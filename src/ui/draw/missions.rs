//! The Missions tab, the missions on the Launches tab, and their
//! dialogs (28_1_MISSIONS_TAB.md §2, §6).

use super::*;
use crate::mission::{Bound, ContractSlot, DryRun, MissionRun, MissionScript, RoleId, RoleStart, RunState, SlotStart};
use crate::ui::{EditorPane, EditorSub, MissionLaunchState, Planning, ScriptEditorState};

fn dim() -> Style {
    Style::default().fg(Color::DarkGray)
}

/// The width a step is given before its figures.
const STEP_WIDTH: usize = 40;

/// The script's steps, one line each, styled by `style(step index)`;
/// with a dry run, the delta-v each flight leaves and its days, and the
/// reason under the step that does not close.
fn step_lines(script: &MissionScript, dry: Option<&DryRun>, style: impl Fn(usize) -> (&'static str, Style)) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (i, step) in script.steps.iter().enumerate() {
        let (mark, base) = style(i);
        let mut text = format!(" {mark}{:>2}  {}", i + 1, script.describe_step(step));
        let report = dry.and_then(|d| d.steps.get(i));
        if let Some(r) = report {
            let pad = STEP_WIDTH.saturating_sub(text.chars().count());
            text.push_str(&" ".repeat(pad));
            match r.dv_left {
                Some(dv) => text.push_str(&format!(" {dv:>7.0}")),
                None if unknown(step, r) => text.push_str("       ?"),
                None => text.push_str("        "),
            }
            if r.days > 0 {
                text.push_str(&format!(" {:>5}", r.days));
            }
        }
        let problem = report.and_then(|r| r.problem.as_ref());
        lines.push(Line::from(Span::styled(text, if problem.is_some() { Style::default().fg(Color::Red) } else { base })));
        if let Some(p) = problem {
            lines.push(Line::from(Span::styled(format!("      ✗ {}", p.describe(script)), Style::default().fg(Color::Red))));
        }
    }
    lines
}

/// Whether a flight has no figures because its vehicle fell short on an
/// earlier one.
fn unknown(step: &crate::mission::Step, report: &crate::mission::StepReport) -> bool {
    matches!(step, crate::mission::Step::Fly { .. }) && report.dv_left.is_none() && report.problem.is_none()
}

fn start_words(script: &MissionScript, start: RoleStart) -> String {
    match start {
        RoleStart::OnPad => "on pad".into(),
        RoleStart::CarriedBy(on) => format!("on {}", script.role(on).map_or("?", |r| r.name.as_str())),
        RoleStart::Parked => "already in space".into(),
    }
}

/// A role's design, by name, and whether it is only a draft.
fn design_words(game: &GameState, project: crate::rocket_project::RocketProjectId) -> String {
    match game.player_company.rocket_projects.iter().find(|rp| rp.project_id == project) {
        Some(rp) if rp.is_proposed() => format!("{} (draft)", rp.design.name),
        Some(rp) => rp.design.name.clone(),
        None => "no design".into(),
    }
}

/// Units on the shelf against units the script takes, per design, on as
/// many lines of `width` columns as that needs.
fn hardware_lines(game: &GameState, script: &MissionScript, width: u16) -> Vec<Line<'static>> {
    let needs = script.units_needed();
    let parts: Vec<String> = needs.iter().map(|&(project, needed)| {
        let rp = game.player_company.rocket_projects.iter().find(|rp| rp.project_id == project);
        let have = game.player_company.manufacturing.inventory.rockets.iter().filter(|r| r.rocket_project_id == project).count();
        let status = match rp.map(|rp| &rp.status) {
            Some(DesignStatus::Proposed { .. }) => " (draft)".to_string(),
            Some(s @ DesignStatus::InDesign { .. }) => format!(" ({})", s.label()),
            _ => String::new(),
        };
        format!("{} {have}/{needed}{status}", rp.map_or("?", |rp| rp.design.name.as_str()))
    }).collect();
    let mut lines = vec!["  Hardware:".to_string()];
    for part in if parts.is_empty() { vec!["nothing from the shelf".to_string()] } else { parts } {
        let line = lines.last_mut().expect("starts with one");
        if line.chars().count() + part.chars().count() + 3 > width.saturating_sub(2) as usize {
            lines.push(format!("            {part}"));
        } else {
            line.push_str(if line.ends_with(':') { " " } else { " · " });
            line.push_str(&part);
        }
    }
    lines.into_iter().map(Line::from).collect()
}

/// What a slot carries and how it comes aboard.
fn slot_words(script: &MissionScript, slot: &ContractSlot) -> String {
    match slot.start {
        SlotStart::Aboard(on) => format!("cargo on {}", script.role(on).map_or("?", |r| r.name.as_str())),
        SlotStart::Collected(c) => format!("{} from {}", c.kind.name(), c.from.location().display_name),
    }
}

/// A warning for each slot whose cargo no step delivers.
fn undelivered_lines(script: &MissionScript, width: u16) -> Vec<Line<'static>> {
    script.undelivered()
        .flat_map(|s| wrap_words(&format!("! {} is never delivered, so it cannot fly a contract", s.name), width.saturating_sub(6) as usize))
        .map(|l| Line::from(Span::styled(format!("  {l}"), Style::default().fg(Color::Yellow))))
        .collect()
}

/// A saved script: roles, slots, hardware, steps with margins.
fn script_lines(game: &GameState, script: &MissionScript, width: u16) -> Vec<Line<'static>> {
    let (dry, missing) = match game.planning_dry_run(script) {
        Ok(dry) => (Some(dry), None),
        Err(role) => (None, Some(role)),
    };
    let verdict = match (&dry, missing) {
        (Some(d), _) if d.closes() => Span::styled(format!("{} days · closes", d.total_days()), Style::default().fg(Color::Green)),
        (Some(_), _) => Span::styled("does not close", Style::default().fg(Color::Red)),
        (None, _) => Span::styled("no margins", dim()),
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled(format!("  {}   ", script.name), Style::default().add_modifier(Modifier::BOLD)),
            verdict,
        ]),
        Line::from(""),
    ];
    for role in &script.roles {
        let design = design_words(game, role.project);
        lines.push(Line::from(format!("  {} ({design}, {})", role.name, start_words(script, role.start))));
    }
    for slot in &script.contracts {
        lines.push(Line::from(format!("  {} ({}, planned at {})", slot.name, slot_words(script, slot), format_mass(slot.planning_kg))));
    }
    lines.extend(hardware_lines(game, script, width));
    lines.extend(undelivered_lines(script, width));
    lines.push(Line::from(""));
    if let Some(role) = missing {
        let name = script.role(role).map_or("?", |r| r.name.as_str());
        lines.push(Line::from(Span::styled(format!("  There is no spacecraft free to play {name}."), Style::default().fg(Color::Yellow))));
    }
    if dry.is_some() {
        lines.push(hint_line(format!("{:STEP_WIDTH$} {:>7} {:>5}", "", "Δv left", "days")));
    }
    lines.extend(step_lines(script, dry.as_ref(), |_| ("  ", Style::default())));
    lines
}

pub(super) fn draw_missions_tab(frame: &mut Frame, app: &App, area: Rect, border_style: Style) {
    let scripts = &app.game.player_company.mission_scripts;
    let title = " Missions [N]ew [Enter] Edit [L]aunch [C]opy [X] Delete ";
    if scripts.is_empty() {
        let block = Block::default().borders(Borders::ALL).border_style(border_style).title(" Missions [N]ew ");
        frame.render_widget(Paragraph::new(vec![Line::from("  No mission scripts yet. Press [N] to write one.")]).block(block), area);
        return;
    }
    // Side by side where the listing keeps its width, else stacked.
    let split = if area.width >= 90 {
        Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(26), Constraint::Min(60)])
    } else {
        Layout::default().direction(Direction::Vertical)
            .constraints([Constraint::Length((scripts.len() as u16 + 2).min(6)), Constraint::Min(8)])
    }.split(area);

    let rows: Vec<Line> = scripts.iter().enumerate().map(|(i, s)| {
        let selected = i == app.selected_item;
        Line::from(Span::styled(format!("{}{}", if selected { "▶ " } else { "  " }, s.name), selected_style(selected)))
    }).collect();
    let scroll = (app.selected_item + 1).saturating_sub(split[0].height.saturating_sub(2) as usize) as u16;
    // The keys go on whichever pane is wide enough for them.
    let (list_title, detail_title) = if area.width >= 90 { (" Missions ", title) } else { (title, "") };
    frame.render_widget(
        Paragraph::new(rows).scroll((scroll, 0)).block(Block::default().borders(Borders::ALL).border_style(border_style).title(list_title)),
        split[0],
    );
    let lines = scripts.get(app.selected_item).map(|s| script_lines(&app.game, s, split[1].width)).unwrap_or_default();
    let over = lines.len().saturating_sub(split[1].height.saturating_sub(2) as usize);
    let detail_scroll = app.content_scroll.min(over) as u16;
    let more = if (detail_scroll as usize) < over { " [PgDn] more " } else { "" };
    frame.render_widget(
        Paragraph::new(lines).scroll((detail_scroll, 0)).block(Block::default().borders(Borders::ALL).border_style(border_style).title(detail_title).title_bottom(more)),
        split[1],
    );
}

/// How a mission stands, in a few words.
fn run_status(run: &MissionRun) -> Span<'static> {
    let steps = run.script.steps.len();
    match &run.state {
        RunState::Running => {
            // One space where the listing lines its verbs up.
            let step = run.script.steps.get(run.cursor).map_or(String::new(), |s| run.script.describe_step(s));
            let step = step.split_whitespace().collect::<Vec<_>>().join(" ");
            Span::raw(format!("step {}/{steps}  {step}", run.cursor + 1))
        }
        RunState::Done => Span::styled("complete", Style::default().fg(Color::Green)),
        RunState::Stopped { step, reason } =>
            Span::styled(format!("stopped at step {}: {reason}", step + 1), Style::default().fg(Color::Red)),
    }
}

/// The missions section of the Launches tab; nothing when there are
/// none.
pub(super) fn mission_run_lines(app: &App) -> Vec<Line<'static>> {
    let runs = &app.game.mission_runs;
    if runs.is_empty() {
        return Vec::new();
    }
    let selected = app.selected_mission_run();
    let mut lines = vec![hint_line("  ── Missions ──  [Enter] Details  [X] Clear")];
    for (i, run) in runs.iter().enumerate() {
        let on = selected == Some(i);
        lines.push(Line::from(vec![
            Span::styled(format!("{}{}  ", if on { "▶ " } else { "  " }, run.script.name), selected_style(on)),
            run_status(run),
        ]));
    }
    lines.push(Line::from(""));
    lines
}

/// The mission a vehicle is flying, to put after its name.
pub(super) fn mission_tag(game: &GameState, vehicle: crate::rocket::RocketId) -> Span<'static> {
    match game.vehicle_on_mission(vehicle) {
        Some(run) => Span::styled(format!("[{}]  ", run.script.name), Style::default().fg(Color::Cyan)),
        None => Span::raw(""),
    }
}

pub(super) fn draw_mission_run_modal(frame: &mut Frame, app: &App, run: &MissionRun, area: Rect) {
    let game = &app.game;
    let area = centered_rect(84, 84, area);
    frame.render_widget(Clear, area);
    let mut lines = vec![
        Line::from(vec![Span::raw(format!("  Launched {}   ", run.started)), run_status(run)]),
        Line::from(""),
    ];
    for (i, (role, state)) in run.script.roles.iter().zip(&run.roles).enumerate() {
        let place = match &state.bound {
            Bound::Released if run.is_running() => "out of the mission".to_string(),
            Bound::Released => "handed back".to_string(),
            _ => game.mission_role_place(run, RoleId(i)),
        };
        lines.push(Line::from(format!("  {}: {place}", role.name)));
    }
    for (slot, filled) in run.script.contracts.iter().zip(&run.contracts) {
        let cargo = match filled.contract {
            None if slot.collected().is_some() => "for no contract".to_string(),
            None => "flown empty".to_string(),
            Some(id) => game.player_company.active_contracts.iter().find(|c| c.id == id)
                .map_or("closed".to_string(), |c| format!("{}, due {}", c.name, c.deadline)),
        };
        lines.push(Line::from(format!("  {}: {cargo}", slot.name)));
    }
    lines.push(Line::from(""));
    let at = lines.len() + run.cursor;
    let stopped = matches!(run.state, RunState::Stopped { .. });
    lines.extend(step_lines(&run.script, None, |i| match i.cmp(&run.cursor) {
        std::cmp::Ordering::Less => ("  ", dim()),
        std::cmp::Ordering::Equal if stopped => ("✗ ", Style::default().fg(Color::Red)),
        std::cmp::Ordering::Equal => ("▶ ", selected_style(true)),
        std::cmp::Ordering::Greater => ("  ", Style::default().fg(Color::White)),
    }));
    lines.push(Line::from(""));
    lines.push(hint_line("  any key to close"));
    // Keep the step in hand on a short screen, with a little after it.
    let height = area.height.saturating_sub(2) as usize;
    let scroll = (at + 3).saturating_sub(height) as u16;
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)).block(modal_block(format!(" {} ", run.script.name))), area);
}

pub(super) fn draw_mission_launch_modal(frame: &mut Frame, app: &App, state: &MissionLaunchState, area: Rect) {
    let game = &app.game;
    let script = &state.script;
    let area = centered_rect(80, 70, area);
    frame.render_widget(Clear, area);
    let mut lines = vec![Line::from("")];
    lines.extend(hardware_lines(game, script, area.width));
    lines.push(Line::from(""));
    let mut row = 0;
    let mut pick = |lines: &mut Vec<Line<'static>>, name: &str, choice: String| {
        let on = row == state.cursor;
        lines.push(Line::from(Span::styled(
            format!("{}{name}: ◀ {choice} ▶", if on { " ▶ " } else { "   " }), selected_style(on),
        )));
        row += 1;
    };
    for p in &state.parked {
        let choice = p.choice().and_then(|id| game.spacecraft.iter().find(|s| s.id == id))
            .map_or("no spacecraft free".to_string(), |s| format!(
                "{} at {}, {}", s.name, contract::destination_display_name(s.location.name()), format_dv(s.remaining_delta_v()),
            ));
        pick(&mut lines, &script.roles[p.what.0].name, choice);
    }
    for p in &state.contracts {
        let choice = p.choice().and_then(|id| game.player_company.active_contracts.iter().find(|c| c.id == id))
            .map_or_else(|| match script.contracts[p.what.0].collected() {
                Some(_) => format!("no contract, {} of our own", format_mass(script.contracts[p.what.0].planning_kg)),
                None => "empty".to_string(),
            }, |c| format!(
                "{}, {}, {}, due {}", c.name, format_mass(c.payload_kg), format_money(c.payment), c.deadline,
            ));
        pick(&mut lines, &script.contracts[p.what.0].name, choice);
    }
    lines.extend(undelivered_lines(script, area.width));
    if state.rows() > 0 {
        lines.push(Line::from(""));
    }
    match game.check_mission(script, &state.parked_choices(), &state.contract_choices()) {
        Ok(check) => lines.push(Line::from(Span::styled(
            format!("  Ready to launch: {} days", check.dry.total_days()), Style::default().fg(Color::Green),
        ))),
        Err(why) => for l in wrap_words(&format!("Cannot launch: {why}"), area.width.saturating_sub(6) as usize) {
            lines.push(Line::from(Span::styled(format!("  {l}"), Style::default().fg(Color::Red))));
        },
    }
    lines.push(Line::from(""));
    let change = if state.rows() > 0 { "[↑↓] Row  [←→] Change  " } else { "" };
    lines.push(hint_line(format!("  {change}[Enter] Launch  [Esc] Cancel")));
    render_modal(frame, area, format!(" Launch {} ", script.name), lines);
}

// ── The script editor ────────────────────────────────────────────────

/// What the dry run says about one step, in words under the listing.
fn step_detail(script: &MissionScript, dry: Option<&DryRun>, step: usize) -> String {
    let Some(r) = dry.and_then(|d| d.steps.get(step)) else { return String::new() };
    if let Some(p) = &r.problem {
        return p.describe(script);
    }
    if unknown(&script.steps[step], r) {
        return "Not known: this vehicle has already fallen short".into();
    }
    let mut parts = Vec::new();
    if let (Some(need), Some(left)) = (r.dv_needed, r.dv_left) {
        parts.push(format!("needs {need:.0} m/s, leaves {left:.0}"));
    }
    if let Some(kg) = r.load_kg.filter(|kg| *kg > 0.0) {
        parts.push(format!("carrying {}", format_mass(kg)));
    }
    parts.extend(r.entry.as_ref().map(|v| v.summary()));
    parts.extend(r.landing.as_ref().map(|v| v.summary()));
    parts.join(" · ")
}

pub(super) fn draw_script_editor(frame: &mut Frame, app: &App, state: &ScriptEditorState, area: Rect) {
    let game = &app.game;
    let script = &state.script;
    let dry = state.dry_run(game);
    let rows = Layout::default().direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(3)]).split(area);
    let panes = Layout::default().direction(Direction::Horizontal)
        .constraints([Constraint::Length(if area.width >= 110 { 46 } else { 23 }), Constraint::Min(40)]).split(rows[0]);
    let border = |pane| if state.pane == pane { Style::default().fg(Color::Yellow) } else { Style::default() };

    // Roles, then slots. Each is its name, with what it is under it.
    let mut left: Vec<Line> = Vec::new();
    let entry = |left: &mut Vec<Line>, i: usize, name: &str, what: String| {
        let on = i == state.left && state.pane == EditorPane::Roles;
        left.push(Line::from(Span::styled(format!("{}{name}", if on { "▶ " } else { "  " }), selected_style(on))));
        left.push(hint_line(format!("    {what}")));
    };
    for (i, role) in script.roles.iter().enumerate() {
        let design = design_words(game, role.project);
        let start = match (role.start, state.planning[i]) {
            (RoleStart::Parked, Planning::FreshAt(at)) => format!("fresh at {}", at.location().display_name),
            (RoleStart::Parked, Planning::Spacecraft(id)) => game.spacecraft.iter().find(|s| s.id == id)
                .map_or("gone".into(), |s| format!("{} at {}", s.name, s.location.location().display_name)),
            _ => start_words(script, role.start),
        };
        entry(&mut left, i, &role.name, format!("{design}, {start}"));
    }
    for (i, slot) in script.contracts.iter().enumerate() {
        entry(&mut left, script.roles.len() + i, &slot.name, format!("{}, {}", slot_words(script, slot), format_mass(slot.planning_kg)));
    }
    if left.is_empty() {
        left.push(Line::from("  No roles yet: [A]"));
    }
    let shown = panes[0].height.saturating_sub(2) as usize;
    let scroll = (state.left * 2 + 2).saturating_sub(shown) as u16;
    frame.render_widget(
        Paragraph::new(left).scroll((scroll, 0))
            .block(Block::default().borders(Borders::ALL).border_style(border(EditorPane::Roles)).title(" Roles and cargo ")),
        panes[0],
    );

    let verdict = match &dry {
        None => String::new(),
        Some(_) if script.steps.is_empty() => String::new(),
        Some(d) if d.closes() => format!("{} days · closes ", d.total_days()),
        Some(_) => "does not close ".into(),
    };
    let mut lines = Vec::new();
    // What is wrong with the script itself comes before any margin.
    let problems = script.validate();
    if !script.roles.is_empty() {
        lines.extend(problems.iter().map(|p| Line::from(Span::styled(format!("  ✗ {p}"), Style::default().fg(Color::Red)))));
    }
    // Not while there is nothing to deliver it with yet.
    if !script.steps.is_empty() {
        lines.extend(undelivered_lines(script, panes[1].width));
    }
    lines.push(hint_line(format!("{:STEP_WIDTH$} {:>7} {:>5}", "", "Δv left", "days")));
    let head = lines.len();
    if script.steps.is_empty() {
        lines.push(Line::from("  No steps yet: [A]"));
    }
    let margins = dry.as_ref().filter(|_| problems.is_empty());
    lines.extend(step_lines(script, margins, |i| {
        let on = i == state.step && state.pane == EditorPane::Steps;
        (if on { "▶ " } else { "  " }, selected_style(on))
    }));
    // The selected step and the reason under it, if it has one, stay on
    // screen above the detail line.
    let split = Layout::default().direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(3)]).split(panes[1]);
    let reasons = margins.map_or(0, |d| d.steps.iter().take(state.step + 1).filter(|s| s.problem.is_some()).count());
    let at = head + state.step + reasons;
    let scroll = (at + 1).saturating_sub(split[0].height.saturating_sub(2) as usize) as u16;
    frame.render_widget(
        Paragraph::new(lines).scroll((scroll, 0))
            .block(Block::default().borders(Borders::ALL).border_style(border(EditorPane::Steps)).title(format!(" {}   {verdict}", script.name))),
        split[0],
    );
    frame.render_widget(
        Paragraph::new(format!(" {}", step_detail(script, margins, state.step))).block(Block::default().borders(Borders::ALL)),
        split[1],
    );

    let (text, style) = match &app.status_message {
        Some(msg) => (format!(" {msg} "), Style::default().fg(Color::Yellow)),
        None => {
            let (keys, selected) = match state.pane {
                EditorPane::Roles => (crate::ui::keys::SCRIPT_ROLES, state.left_rows() > 0),
                EditorPane::Steps => (crate::ui::keys::SCRIPT_STEPS, !script.steps.is_empty()),
            };
            // The way out first: it is what must survive a narrow screen.
            let all = [crate::ui::keys::SCRIPT_EDITOR, keys].concat();
            (hint_line_for(&all, selected, rows[1]), dim())
        }
    };
    frame.render_widget(Paragraph::new(text).style(style).block(Block::default().borders(Borders::ALL)), rows[1]);
}

/// Whatever the editor has open over itself.
pub(super) fn draw_script_editor_sub(frame: &mut Frame, state: &ScriptEditorState, screen: Rect) {
    let area = centered_rect(76, 70, screen);
    match &state.sub {
        EditorSub::Main => {}
        EditorSub::Help => draw_help_modal(frame, &crate::ui::HelpScope::ScriptEditor, screen),
        EditorSub::Verb => {
            frame.render_widget(Clear, area);
            let lines = [
                ("F", "Fly", "launch, fly on, or land"),
                ("R", "Release", "let go of a vehicle that is aboard"),
                ("D", "Dock", "take a vehicle aboard"),
                ("L", "Load", "collect cargo where it is found"),
                ("T", "Transfer", "move cargo between docked vehicles"),
                ("V", "Deliver", "hand over a contract's cargo"),
                ("W", "Wait", "days in place"),
                ("B", "Abandon", "leave a vehicle behind"),
            ].iter().map(|(k, verb, what)| Line::from(format!("  [{k}] {verb:<9}{what}")));
            let mut all = vec![Line::from("")];
            all.extend(lines);
            all.extend([Line::from(""), hint_line("  any other key: cancel")]);
            render_modal(frame, area, " Add Step ", all);
        }
        EditorSub::Pick { title, rows, selected } => {
            frame.render_widget(Clear, area);
            let shown = area.height.saturating_sub(4) as usize;
            let first = (selected + 1).saturating_sub(shown);
            let width = rows.iter().map(|r| r.label.chars().count()).max().unwrap_or(0).min(44);
            let mut lines: Vec<Line> = rows.iter().enumerate().skip(first).take(shown).map(|(i, r)| {
                let on = i == *selected;
                let style = if r.ok { selected_style(on) } else if on { dim().add_modifier(Modifier::BOLD) } else { dim() };
                let note = if r.ok { dim() } else { Style::default().fg(Color::Red) };
                Line::from(vec![
                    Span::styled(format!(" {}{:<width$}  ", if on { "▶ " } else { "  " }, r.label), style),
                    Span::styled(r.note.clone(), note),
                ])
            }).collect();
            lines.push(Line::from(""));
            lines.push(hint_line("  [↑↓] Select  [Enter] Choose  [Esc] Cancel"));
            render_modal(frame, area, format!(" {title} "), lines);
        }
        EditorSub::Text { field, buffer } => {
            let area = centered_rect(60, 30, screen);
            frame.render_widget(Clear, area);
            render_modal(frame, area, format!(" {} ", field.label()), vec![
                Line::from(""),
                Line::from(format!("  > {buffer}█")),
                Line::from(""),
                hint_line("  [Enter] Accept  [Esc] Cancel"),
            ]);
        }
    }
}

// ── The mission, seen from the rocket designer ───────────────────────

/// The most lines the strip takes from the designer.
const STRIP_LINES: usize = 4;

/// What the design on screen does to the mission it is for (§4): each
/// flight's delta-v left, with the change since the designer was
/// opened. The title, and the lines.
pub(super) fn mission_strip(
    app: &App, state: &RocketDesignerState, session: &crate::ui::DraftSession, width: u16,
) -> (String, Vec<Line<'static>>) {
    let script = session.script();
    let name = format!(" {}: {} ", script.name, script.role(session.role()).map_or("?", |r| r.name.as_str()));
    let Some(dry) = session.dry_run(&app.game, &state.stage_groups) else {
        return (name, vec![hint_line("  Add a stage to see the mission")]);
    };
    let title = if dry.closes() { format!("{name}  {} days · closes ", dry.total_days()) } else { format!("{name}  does not close ") };

    // One piece per flight, and whether it says anything new.
    let mut pieces: Vec<(String, Style, bool)> = Vec::new();
    for (i, (step, now)) in script.steps.iter().zip(&dry.steps).enumerate() {
        if let Some(p) = &now.problem {
            pieces.push((format!("{} ✗ {}", i + 1, p.describe(script)), Style::default().fg(Color::Red), true));
            continue;
        }
        let crate::mission::Step::Fly { who, to } = step else { continue };
        let Some(left) = now.dv_left else {
            let role = script.role(*who).map_or("?", |r| r.name.as_str());
            pieces.push((format!("{} {role} → {}  ?", i + 1, to.location().short_name), dim(), false));
            continue;
        };
        let was = session.before.as_ref().and_then(|b| b.steps.get(i)).filter(|r| r.problem.is_none()).and_then(|r| r.dv_left);
        let change = was.map(|was| left.round() - was.round()).filter(|c| *c != 0.0);
        let text = format!("{} {} → {}  {left:.0}", i + 1, script.role(*who).map_or("?", |r| r.name.as_str()), to.location().short_name);
        let style = match change {
            Some(c) if c > 0.0 => Style::default().fg(Color::Green),
            Some(_) => Style::default().fg(Color::Yellow),
            None => Style::default(),
        };
        pieces.push((change.map_or(text.clone(), |c| format!("{text} ({c:+.0})")), style, change.is_some() || *who == session.role()));
    }
    if pieces.is_empty() {
        return (title, vec![hint_line("  No flights in the mission yet")]);
    }
    let mut lines = strip_lines(&pieces, width);
    if lines.len() > STRIP_LINES {
        // The flights this design has no part in give way.
        pieces.retain(|(_, _, news)| *news);
        lines = strip_lines(&pieces, width);
        lines.truncate(STRIP_LINES);
    }
    (title, lines)
}

/// The pieces on as few lines as hold them whole.
fn strip_lines(pieces: &[(String, Style, bool)], width: u16) -> Vec<Line<'static>> {
    let room = width.saturating_sub(4) as usize;
    let mut lines: Vec<Vec<Span>> = vec![vec![Span::raw(" ")]];
    let mut used = 1;
    for (text, style, _) in pieces {
        let len = text.chars().count();
        if used > 1 && used + 3 + len > room {
            lines.push(vec![Span::raw(" ")]);
            used = 1;
        }
        if used > 1 {
            lines.last_mut().expect("starts with one").push(Span::styled(" · ", dim()));
            used += 3;
        }
        lines.last_mut().expect("starts with one").push(Span::styled(text.clone(), *style));
        used += len;
    }
    lines.into_iter().map(Line::from).collect()
}
