//! The engine, reactor and power editor modals.

use super::*;

/// Non-linear engine editor. The cursor walks four rows:
/// 0=Name, 1=Cycle, 2=Preset, 3=Scale. When `text_input` is Some, a
/// sub-modal text/number entry is overlaid (for Name or Scale).
///
/// There is no nozzle row — a project designs an engine *family* and
/// each stage picks its own bell in the rocket designer ([V] there).
pub(super) fn draw_engine_editor_modal(
    frame: &mut Frame,
    app: &App,
    project_id: crate::engine_project::EngineProjectId,
    cursor: usize,
    text_input: Option<(&str, String)>,
    standalone: bool,
    area: Rect,
) {
    let ep = match app.game.player_company.find_engine_project(project_id) {
        Some(ep) => ep,
        None => return,
    };
    let row_count = 4; // Name, Cycle, Preset, Size
    let cursor = cursor.min(row_count - 1);

    let row_label = |row: usize, sel: bool| -> &'static str {
        if sel && cursor == row { "▶" } else { " " }
    };
    let row_style = |row: usize| -> Style {
        if cursor == row {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else { Style::default() }
    };

    let mut lines = vec![
        hint_line(format!(" Status: {}{}", ep.status.label(), match &ep.status {
                crate::engine_project::EngineDesignStatus::Proposed { .. } => " (new draft)",
                crate::engine_project::EngineDesignStatus::Testing { .. } => " (read-only)",
                _ => "",
            })),
        Line::from(""),
    ];

    lines.push(Line::from(Span::styled(
        format!(" {} Name:   {}", row_label(0, true), ep.design.name),
        row_style(0),
    )));
    lines.push(Line::from(Span::styled(
        format!(" {} Cycle:  {}", row_label(1, true),
            crate::ui::editors::CycleChoice::of(ep.design.cycle, ep.spec.preset).label()),
        row_style(1),
    )));
    lines.push(Line::from(Span::styled(
        format!(" {} Preset: {}", row_label(2, true), ep.spec.preset.name()),
        row_style(2),
    )));
    // An experimental propellant carries its technology's deficiencies,
    // which stay hidden until the design completes.
    let company_unsolved = |tech: &crate::technology::Technology| {
        !tech.unsolved_for(&app.game.player_company.solved_deficiencies).is_empty()
    };
    // One line per technology the draft is on with something to solve.
    for tech in app.game.technologies.iter()
        .filter(|t| ep.technology_ids.contains(&t.id))
        .filter(|tech| company_unsolved(tech) || tech.deficiencies.iter().any(|d| ep.tech_deficiency_ids.contains(&d.id)))
    {
        let risk = match tech.difficulty {
            0 => "low risk",
            1 => "moderate risk",
            _ => "high risk",
        };
        let detail = if ep.tech_deficiency_ids.is_empty() && matches!(
            ep.status,
            crate::engine_project::EngineDesignStatus::Proposed { .. }
                | crate::engine_project::EngineDesignStatus::InDesign { .. }
        ) {
            "deficiencies show when designed".to_string()
        } else {
            let left = tech.deficiencies.iter().filter(|d| ep.tech_deficiency_ids.contains(&d.id)).count();
            if left == 0 {
                "no deficiencies left to solve".to_string()
            } else {
                format!("{} deficienc{} to revise out", left, if left == 1 { "y" } else { "ies" })
            }
        };
        lines.push(Line::from(Span::styled(
            format!("   ⚗ Experimental {} ({}): {}", tech.name, risk, detail),
            Style::default().fg(Color::Magenta),
        )));
    }
    // Size reads as the figure the player knows it by; the stored size
    // (throat, power, area) sits behind it.
    let size_label = match crate::engine_project::SizeUnit::of_cycle(ep.design.cycle) {
        crate::engine_project::SizeUnit::ThroatArea => format_thrust_n(ep.design.thrust_n),
        crate::engine_project::SizeUnit::InputPower => format!(
            "{} ({})", format_power_w(ep.design.power_draw_w()), format_thrust_n(ep.design.thrust_n)),
        crate::engine_project::SizeUnit::SailArea => format!(
            "{:.0} m² ({} at 1 AU)", ep.spec.size, format_thrust_n(ep.design.thrust_n)),
    };
    lines.push(Line::from(Span::styled(
        format!(" {} Size:   {}", row_label(3, true), size_label),
        row_style(3),
    )));

    // One line per bell. The sea-level bell shows what it does on the
    // pad (and in vacuum, which the ascent charges by altitude); the
    // vacuum bell shows its vacuum figures. A vacuum-only family has
    // just the second line.
    lines.push(Line::from(""));
    let cfg = &app.game.balance.nozzle;
    let bells = BellFigures::of_project(ep, cfg);
    let bell_line = |label: &str, e: &crate::engine::EngineDesign, isp: String| {
        format!(" {label:<12}{isp:<22}{:>9}{:>12}",
            format_thrust_n(e.thrust_n), format_kg(e.mass_kg))
    };
    if let Some(sl) = &bells.sea_level {
        lines.push(Line::from(bell_line("Sea level:", sl,
            format!("{:.0} s pad · {:.0} s vac", sl.isp_s * sl.isp_fraction_at(PAD_PRESSURE_PA), sl.isp_s))));
    }
    lines.push(Line::from(bell_line("Vacuum:", &bells.vacuum, format!("{:.0} s vac", bells.vacuum.isp_s))));
    let mut detail: Vec<String> = Vec::new();
    if let Some((chamber_pressure_pa, _, _)) = bells.vacuum.propulsion.bell() {
        detail.push(format!("chamber {:.0} bar", chamber_pressure_pa / 100_000.0));
    }
    if ep.design.power_draw_w() > 0.0 {
        detail.push(format!("power {}", format_power_w(ep.design.power_draw_w())));
    }
    if !detail.is_empty() {
        lines.push(hint_line(format!("             {}", detail.join(" · "))));
    }
    let (work_completed, work_required) = match &ep.status {
        crate::engine_project::EngineDesignStatus::Proposed { work_required } => (0.0, *work_required),
        crate::engine_project::EngineDesignStatus::InDesign { work_completed, work_required } => (*work_completed, *work_required),
        crate::engine_project::EngineDesignStatus::Revising { work_completed, .. } => (*work_completed, 0.0),
        crate::engine_project::EngineDesignStatus::Testing { work_completed } => (*work_completed, 0.0),
    };
    lines.push(Line::from(format!(
        " Complexity: {} (build {})    Work: {:.0} / {:.0}",
        ep.complexity, ep.build_complexity(), work_completed, work_required,
    )));

    lines.push(Line::from(""));
    let footer = if standalone {
        " [↑↓] Move  [←→] Change  [Enter] Edit text  [D] Done  [Esc] Cancel"
    } else {
        " [↑↓] Move  [←→] Change  [Enter] Edit text  [Esc] Back"
    };
    lines.push(Line::from(Span::styled(footer, Style::default().fg(Color::DarkGray))));

    if let Some((field, buffer)) = text_input {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!(" Edit {}:  > {}█", field, buffer),
            Style::default().fg(Color::Yellow),
        )));
        lines.push(Line::from(Span::styled(
            " [Enter] Apply   [Esc] Cancel".to_string(),
            Style::default().fg(Color::DarkGray),
        )));
    }

    render_modal(frame, area, " Engine Editor ", lines);
}

pub(super) fn draw_reactor_editor_modal(
    frame: &mut Frame,
    app: &App,
    project_id: crate::reactor_project::ReactorProjectId,
    cursor: usize,
    text_input: Option<(&str, String)>,
    area: Rect,
) {
    use crate::reactor::EnrichmentLevel;
    use crate::reactor_project::ReactorDesignStatus;

    let rp = match app.game.player_company.find_reactor_project(project_id) {
        Some(rp) => rp,
        None => return,
    };
    const ROW_COUNT: usize = 3; // Name, Scale, Enrichment
    let cursor = cursor.min(ROW_COUNT - 1);

    let row_label = |row: usize| -> &'static str {
        if cursor == row { "▶" } else { " " }
    };
    let row_style = |row: usize| -> Style {
        if cursor == row {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else { Style::default() }
    };

    let status_label = format!("{}{}", rp.status.label(), match &rp.status {
        ReactorDesignStatus::Proposed { .. } => " (new draft)",
        ReactorDesignStatus::Testing { .. } => " (read-only)",
        _ => "",
    });

    // Enrichment row: list the levels, dim ones still gated by
    // reputation, mark the current pick, and annotate the row's tail
    // with the next reputation gate so the player sees what they're
    // working toward.
    let reputation = app.game.player_company.reputation.total();
    let enrichment_segments: Vec<String> = EnrichmentLevel::ALL.iter().map(|lvl| {
        let mark_l = if *lvl == rp.design.enrichment { "[" } else { " " };
        let mark_r = if *lvl == rp.design.enrichment { "]" } else { " " };
        format!("{}{}{}", mark_l, lvl.display_name(), mark_r)
    }).collect();
    let next_gate_hint = EnrichmentLevel::ALL.iter()
        .find(|lvl| !lvl.available_at(reputation, &app.game.balance.reputation))
        .map(|lvl| format!("(next: {} at {:.0} rep, you have {:.0})",
            lvl.display_name(), lvl.min_reputation(&app.game.balance.reputation), reputation))
        .unwrap_or_else(|| "(all enrichments unlocked)".into());
    let enrichment_row = format!(
        " {} Enrichment: {}  {}",
        row_label(2),
        enrichment_segments.join(" "),
        next_gate_hint,
    );

    let mut lines = vec![
        hint_line(format!(" Status: {}", status_label)),
        Line::from(""),
        Line::from(Span::styled(
            format!(" {} Name:  {}", row_label(0), rp.design.name),
            row_style(0),
        )),
        Line::from(Span::styled(
            format!(" {} Scale: {:.3}×", row_label(1), rp.design.scale),
            row_style(1),
        )),
        Line::from(Span::styled(enrichment_row, row_style(2))),
        Line::from(""),
        Line::from(format!(
            " Output:  {}   Temperature: {:.0} K",
            format_power_w(rp.design.steady_w), rp.design.temperature_k,
        )),
        Line::from(format!(
            " Mass:    {} (reactor {} + radiator {})",
            format_kg(rp.design.mass_kg),
            format_kg(rp.design.reactor_mass_kg),
            format_kg(rp.design.radiator.mass_kg),
        )),
        Line::from(format!(
            " Material: ${:.1}M",
            rp.design.material_cost / 1_000_000.0,
        )),
    ];

    let (work_completed, work_required) = match &rp.status {
        ReactorDesignStatus::Proposed { work_required } => (0.0, *work_required),
        ReactorDesignStatus::InDesign { work_completed, work_required } =>
            (*work_completed, *work_required),
        ReactorDesignStatus::Testing { work_completed } => (*work_completed, 0.0),
        ReactorDesignStatus::Revising { work_completed, .. } => (*work_completed, 0.0),
    };
    lines.push(Line::from(format!(
        " Complexity: {}    Work: {:.0} / {:.0}",
        rp.complexity, work_completed, work_required,
    )));

    lines.push(Line::from(""));
    let footer = if matches!(rp.status, ReactorDesignStatus::Proposed { .. }) {
        " [↑↓] Field  [←→] Change  [Enter] Edit text  [D] Done  [Esc] Cancel"
    } else {
        " [↑↓] Field  [←→] Change  [Enter] Edit text  [Esc] Back"
    };
    lines.push(Line::from(Span::styled(
        footer.to_string(),
        Style::default().fg(Color::DarkGray),
    )));

    if let Some((field, buffer)) = text_input {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!(" Edit {}:  > {}█", field, buffer),
            Style::default().fg(Color::Yellow),
        )));
        lines.push(Line::from(Span::styled(
            " [Enter] Apply   [Esc] Cancel".to_string(),
            Style::default().fg(Color::DarkGray),
        )));
    }

    render_modal(frame, area, " Reactor Editor ", lines);
}

pub(super) fn draw_power_editor_modal(
    frame: &mut Frame,
    app: &App,
    state: &RocketDesignerState,
    group_index: usize,
    stage_index: usize,
    cursor: usize,
    area: Rect,
) {
    use crate::power::{power_presets, preset_available, source_summary};

    let stage = match state.stage_groups
        .get(group_index)
        .and_then(|g| g.get(stage_index))
    {
        Some(s) => s,
        None => return,
    };
    let group_len = state.stage_groups[group_index].len();
    let stage_label = RocketDesignerState::stage_name(group_index, stage_index, group_len);

    // Live totals for the header. Two demands:
    //   - idle = housekeeping only (always-on draw).
    //   - thrust = housekeeping + engines at full power_draw_w * count.
    // For a chemical engine the two are equal; for an ion stage the
    // thrust draw can be orders of magnitude higher than housekeeping.
    // Header figures read the effective rack — an empty rack still flies the
    // default battery. The Equipped list below deliberately does not: it is
    // the editable set the cursor indexes into, and the default is not
    // something the player can select or remove.
    let supply_w = stage.supply_w(1.0);
    let idle_demand_w = stage.housekeeping_w();
    let engine_draw_w = stage.engine.power_draw_w() * stage.engine_count as f64;
    let thrust_demand_w = idle_demand_w + engine_draw_w;
    let battery_kwd: f64 = stage.effective_power_sources().iter()
        .filter_map(|p| match p.kind {
            crate::power::PowerSourceKind::Battery => Some(p.capacity_kwd),
            _ => None,
        }).sum::<f64>() + 0.0; // an empty sum is -0.0

    let supply_color = if supply_w < idle_demand_w {
        Color::Red
    } else if supply_w < thrust_demand_w {
        Color::Yellow
    } else {
        Color::DarkGray
    };

    let mut lines = vec![
        Line::from(""),
        Line::from(format!("  Power editor — stage {}", stage_label)),
        Line::from(Span::styled(
            format!(
                "  Supply @ 1 AU: {}    Idle demand: {}    Battery: {:.2} kWd",
                format_power_w(supply_w),
                format_power_w(idle_demand_w),
                battery_kwd,
            ),
            Style::default().fg(supply_color),
        )),
    ];
    if engine_draw_w > 0.0 {
        lines.push(hint_line(format!("  Thrust demand: {}", format_power_w(thrust_demand_w))));
    }
    // The same at the end of the mission where the sunlight is weakest.
    let (far_name, far_au) = state.dimmest_end();
    if far_au != 1.0 {
        let far_supply_w = stage.supply_w(far_au);
        // A panel sized for exactly this place is not short of it.
        let short = far_supply_w < idle_demand_w - 1e-6;
        lines.push(Line::from(Span::styled(
            format!("  Supply at {far_name}, {far_au:.2} AU: {}{}", format_power_w(far_supply_w),
                if short { " — short of idle demand" } else { "" }),
            Style::default().fg(if short { Color::Red } else { Color::DarkGray }),
        )));
    }
    lines.push(Line::from(""));

    let n_equipped = stage.power_sources.len();
    let player_reactors: Vec<&crate::reactor_project::ReactorProject> =
        app.game.player_company.installable_reactor_projects().collect();
    // Filter the preset catalog to only those whose tech is unlocked.
    let presets: Vec<&crate::power::PowerPreset> = power_presets().iter()
        .filter(|p| preset_available(p, &app.game.technologies))
        .collect();
    let mut row = 0usize;
    // The list scrolls; what heads or follows a row goes with the next.
    let head = std::mem::take(&mut lines);
    let mut entries: Vec<Vec<Line<'static>>> = Vec::new();

    // A source that can do nothing on this stage says why.
    let problem = |kind: &crate::power::PowerSourceKind| crate::power::fitting_problem(kind, &stage.engine)
        .map_or(String::new(), |why| format!("  ({why})"));

    // Equipped sources
    lines.push(hint_line("  ── Equipped ──"));
    if n_equipped == 0 {
        lines.push(hint_line(format!(
                "    (none fitted — flying the default battery, {battery_kwd:.2} kWd, \
                 about {:.0} day of housekeeping)",
                crate::power::DEFAULT_BATTERY_DAYS,
            )));
    }
    for src in &stage.power_sources {
        let mark = if cursor == row { " ▶ " } else { "   " };
        let style = selected_style(cursor == row);
        lines.push(Line::from(Span::styled(
            format!("{}{}{}", mark, source_summary(src), problem(&src.kind)),
            style,
        )));
        entries.push(std::mem::take(&mut lines));
        row += 1;
    }
    lines.push(Line::from(""));

    // Player-researched reactors (installable when Testing+).
    if !player_reactors.is_empty() {
        lines.push(hint_line("  ── Player Reactors ──"));
        for rp in &player_reactors {
            let mark = if cursor == row { " ▶ " } else { "   " };
            let style = selected_style(cursor == row);
            lines.push(Line::from(Span::styled(
                format!(
                    "{}{}  ({}, {})",
                    mark, rp.design.name,
                    format_power_w(rp.design.steady_w),
                    format_kg(rp.design.mass_kg),
                ),
                style,
            )));
            entries.push(std::mem::take(&mut lines));
            row += 1;
        }
        lines.push(Line::from(""));
    }

    // Add presets
    lines.push(hint_line("  ── Add ──"));
    for preset in presets {
        let mark = if cursor == row { " ▶ " } else { "   " };
        let style = selected_style(cursor == row);
        lines.push(Line::from(Span::styled(
            format!("{}{}{}{}", mark, preset.label,
                if preset.auto_size_solar { format!(" for {far_name}, {far_au:.2} AU") } else { String::new() },
                problem(&(preset.build)(&app.game.balance.costs).kind)),
            style,
        )));
        entries.push(std::mem::take(&mut lines));
        row += 1;
    }
    let foot = vec![
        Line::from(""),
        hint_line("  Panel: [A] Auto-size  [+/-] Resize"),
        hint_line("  [↑↓] Navigate  [Space] Add  [X/Del] Remove  [Esc] Back"),
    ];

    render_list_modal(frame, area, format!(" Power Editor — {} ", stage_label), head, entries, cursor, foot);
}

/// The landing editor (25_2_EDL_CORE.md §5.2): a row for the material,
/// the heat shield, the canopy, the landing burn, the legs and the
/// docking port of the stage, with what each came to when fitted, and under them how the
/// top stage comes down — on Earth when it carries entry hardware, on
/// the mission destination when that is a surface, else a nudge to set
/// a landing site.
pub(super) fn draw_landing_editor_modal(
    frame: &mut Frame,
    app: &App,
    state: &RocketDesignerState,
    group_index: usize,
    stage_index: usize,
    cursor: usize,
    area: Rect,
) {
    use crate::edl::{EntryVerdict, LandingVerdict};
    let Some(stage) = state.stage_groups.get(group_index).and_then(|g| g.get(stage_index)) else { return };
    let group_len = state.stage_groups[group_index].len();
    let stage_label = RocketDesignerState::stage_name(group_index, stage_index, group_len);
    let bal = &app.game.balance;

    let flyback_verdict = crate::edl::flyback_verdict(&crate::rocket::RocketDesign {
        id: crate::rocket::RocketDesignId(0), name: String::new(), stage_groups: state.stage_groups.clone(),
    }, group_index, stage_index);
    let is_top = group_index + 1 == state.stage_groups.len();
    let rows: [(&str, String, String); 7] = [
        ("Material", stage.material.name().to_string(), format!("structure {}", format_mass(stage.structural_mass_kg))),
        ("Heat shield", match &stage.heat_shield {
            Some(h) => h.rating.name().to_string(),
            None => "none".to_string(),
        }, match &stage.heat_shield {
            Some(h) => format!("{:.0} m/s, {:.0} kg/m², {}", h.rating.speed_m_s(), h.areal_density_kg_m2, format_mass(h.mass_kg)),
            None => String::new(),
        }),
        ("Canopy", match &stage.recovery {
            Some(r) => r.kind.name().to_string(),
            None => "none".to_string(),
        }, match &stage.recovery {
            Some(r) => format!("{:.0} m² for {}, {}", r.drag_area_m2, format_mass(r.rated_mass_kg), format_mass(r.mass_kg)),
            None => String::new(),
        }),
        ("Landing burn", match &stage.landing {
            Some(b) => format!("{} engine{}", b.engines, if b.engines == 1 { "" } else { "s" }),
            None => "none".to_string(),
        }, match &stage.landing {
            Some(b) => format!("designed for {}", b.on.location().display_name),
            None => String::new(),
        }),
        ("Legs", if stage.legs.is_some() { "fitted".to_string() } else { "none".to_string() },
            stage.legs.as_ref().map_or(String::new(), |l| format_mass(l.mass_kg))),
        ("Docking port", match (&stage.docking_port, is_top) {
            (Some(_), _) => "fitted".to_string(),
            (None, true) => "none".to_string(),
            (None, false) => "—".to_string(),
        }, match (&stage.docking_port, is_top) {
            (Some(p), true) => format_mass(p.mass_kg),
            (Some(p), false) => format!("{}, no use below the top stage", format_mass(p.mass_kg)),
            (None, _) => String::new(),
        }),
        ("Flyback", match stage.flyback() {
            Some(f) => f.mode.name().to_string(),
            None => if group_index == 0 { "none".to_string() } else { "—".to_string() },
        }, match (&flyback_verdict, stage.flyback()) {
            (Some(crate::edl::FlybackVerdict::Ok(b)), _) => format!("reserve {}", format_mass(b.reserve_kg)),
            (Some(v), _) => v.summary(),
            (None, _) => String::new(),
        }),
    ];

    let mut lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  {} — landing hardware, docking port and material", stage_label),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];
    for (i, (label, value, detail)) in rows.iter().enumerate() {
        let marker = if i == cursor { " ▶ " } else { "   " };
        lines.push(Line::from(Span::styled(
            format!("{}{:<14} {:<16} {}", marker, label, value, detail),
            selected_style(i == cursor),
        )));
    }
    lines.push(Line::from(""));

    // How the top stage comes down: this stage if it is the top, else a
    // note that the top stage is what lands.
    let design = crate::rocket::RocketDesign {
        id: crate::rocket::RocketDesignId(0),
        name: state.rocket_name.clone(),
        stage_groups: state.stage_groups.clone(),
    };
    let verdict_line = |surface: &str| -> Line<'static> {
        let name = crate::contract::destination_display_name(surface);
        let mut parts: Vec<String> = Vec::new();
        let mut bad = false;
        if let Some(entry) = app.game.entry_verdict_for(&design, state.launch_from, surface, state.payload_kg) {
            bad |= !matches!(entry, EntryVerdict::Ok { .. });
            parts.push(entry.summary());
        }
        if let Some(v) = crate::edl::landing_verdict(&design, state.payload_kg, surface, &bal.edl, &bal.bodies) {
            bad |= !v.can_land();
            let warn = matches!(v, LandingVerdict::Hoverslam { .. } | LandingVerdict::TooFast { .. });
            parts.push(v.summary());
            if warn && !bad {
                return Line::from(Span::styled(format!("  On {}: {}", name, parts.join(" · ")), Style::default().fg(Color::Yellow)));
            }
        }
        let style = if bad { Style::default().fg(Color::Red) } else { Style::default() };
        Line::from(Span::styled(format!("  On {}: {}", name, parts.join(" · ")), style))
    };
    // A flyback booster's way back, in words (25_3_REUSE.md §2.2), and
    // what the reserve costs the mission.
    if let Some(v) = &flyback_verdict {
        match v {
            crate::edl::FlybackVerdict::Ok(b) => {
                lines.push(Line::from(format!("  Way back: {}", b.summary())));
                let mut expendable = design.clone();
                if let Some(burn) = expendable.stage_groups[group_index][stage_index].landing.as_mut() {
                    burn.flyback = None;
                }
                let with = crate::rocket_perf::max_payload_to(&design, state.launch_from, state.destination, &app.game.balance);
                let without = crate::rocket_perf::max_payload_to(&expendable, state.launch_from, state.destination, &app.game.balance);
                lines.push(hint_line(format!(
                    "  To {}: {} with the booster coming back, {} expended",
                    crate::contract::destination_display_name(state.destination), format_mass(with), format_mass(without),
                )));
            }
            other => lines.push(Line::from(Span::styled(
                format!("  ▲ flyback: {}", other.summary()), Style::default().fg(Color::Red),
            ))),
        }
    }
    if !is_top {
        if flyback_verdict.is_none() {
            lines.push(hint_line("  (the top stage is what lands; this one is below it)"));
        }
    } else {
        let entry_kit = stage.heat_shield.is_some() || stage.recovery.is_some();
        let landing_kit = stage.landing.is_some() || stage.legs.is_some();
        let dest_is_surface = crate::location::DELTA_V_MAP.surface_properties(state.destination).is_some();
        if entry_kit {
            lines.push(verdict_line("earth_surface"));
        }
        if dest_is_surface && state.destination != "earth_surface" {
            lines.push(verdict_line(state.destination));
        } else if landing_kit && !dest_is_surface {
            lines.push(Line::from(Span::styled(
                "  ▲ set a landing site — [M]".to_string(), Style::default().fg(Color::Red),
            )));
        }
    }
    lines.push(Line::from(""));
    lines.push(hint_line("  [↑↓] Row  [←→/Enter] Change  [M] Landing site  [Esc] Back"));
    if is_top && flyback_verdict.is_none() && group_index == 0 {
        lines.push(hint_line("  Flyback is for a first stage under something: add a stage above."));
    }
    render_modal(frame, area, format!(" Landing — {} ", stage_label), lines);
}
