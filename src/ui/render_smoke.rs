//! Render smoke test (17_4_UI.md step 0): every tab and every reachable
//! modal, drawn over one game with a lot going on, at 80 and 120
//! columns. The simulate oracle never reaches the UI, so this is the
//! gate the UI refactors run behind: a moved helper that panics, or a
//! modal that stops drawing, fails here before anyone plays it.

use ratatui::crossterm::event::KeyCode;

use crate::contract::{Campaign, CampaignId, CampaignStatus};
use crate::flight::Payload;
use crate::location::LocationId;
use crate::policy::{BasicPolicy, CompanyPolicy};
use crate::rocket::RocketId;
use crate::ui::modals::help_tests::{one_rocket_script, render};
use crate::ui::{
    App, DesignerSubMode, EditorField, InputMode, LocationPickerTarget, PickSlot, RocketDesignerState, Tab,
};

/// One company with a bit of everything: the bot runs it for two and a
/// half years (engine and rocket projects in every state, a
/// manufacturing queue, contracts, launches, award history), then it
/// gets a reactor project, two parked spacecraft at the same orbit (so
/// docking has a candidate), a rocket in flight to the Moon, a campaign
/// soliciting bids, and one rocket in inventory to launch.
pub(super) fn rich_app() -> App {
    let mut game = crate::game_state::GameState::new("Smoke Co".into(), 11);
    let mut policy = BasicPolicy::new();
    for _ in 0..900 {
        policy.act(&mut game);
        game.advance_day();
    }
    // Fission is unlocked so the Reactors tab is in the sidebar.
    game.technologies.iter_mut()
        .find(|t| t.id == crate::technology::TECH_FISSION_REACTOR)
        .expect("fission reactor technology exists")
        .unlocked = true;
    let bal = game.balance.clone();
    let company = &mut game.player_company;
    assert!(!company.engine_projects.is_empty() && !company.rocket_projects.is_empty(),
        "fixture premise: the bot has projects after 900 days");
    company.start_proposed_reactor("Smoke Reactor".into(), 1.0, crate::reactor::EnrichmentLevel::Leu, &bal);

    let rp = company.rocket_projects[0].clone();
    // Two spacecraft parked in LEO, one carrying a payload.
    for (i, name) in ["Parked One", "Parked Two"].iter().enumerate() {
        let rocket = rp.design.instantiate(RocketId(500 + i as u64), 0.0);
        game.spacecraft.push(crate::game_state::Spacecraft {
            id: crate::game_state::SpacecraftId(500 + i as u64),
            name: (*name).into(),
            rocket,
            design: rp.design.clone(),
            location: LocationId::of("leo"),
            rocket_project_id: rp.project_id,
            payloads: if i == 0 { vec![Payload::TestMass { mass_kg: 50.0 }] } else { Vec::new() },
            rocket_flaws: Vec::new(),
            stage_engine_flaws: Vec::new(),
        });
    }
    // A rocket in inventory to launch, and one already on its way to the Moon.
    let inventory_id = |n: u64| crate::manufacturing::InventoryItemId(9_000 + n);
    for n in 0..2 {
        game.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
            stage_costs: Vec::new(), stage_flights: Vec::new(),
            item_id: inventory_id(n),
            rocket_project_id: rp.project_id,
            design_id: rp.design.id,
            rocket_name: rp.design.name.clone(),
            build_cost: 15_000_000.0,
            revision: rp.revision,
            rocket_flaws: Vec::new(),
            grounded_until: None,
            stage_engine_flaws: Vec::new(),
        });
    }
    let launched = game.launch_rocket(inventory_id(1), "lunar_orbit", vec![Payload::TestMass { mass_kg: 100.0 }], true);
    assert!(launched.is_some(), "fixture premise: the inventory rocket launches");
    // A mission script, and a mission flying it.
    let script = one_rocket_script(rp.project_id);
    let spare = game.player_company.manufacturing.inventory.rockets.iter()
        .find(|r| r.rocket_project_id == rp.project_id).expect("one left to launch").clone();
    game.start_mission(&script, &[], &[]).expect("fixture premise: the bot's rocket makes LEO");
    game.player_company.manufacturing.inventory.rockets.push(spare);
    game.player_company.mission_scripts.push(script);
    // A campaign soliciting bids.
    let market = &game.markets[0];
    let today = game.date;
    game.active_campaigns.push(Campaign { itinerary: None, collect: None,
        id: CampaignId(7_001),
        name: "Smoke Constellation".into(),
        market_id: market.id,
        destination: "leo".into(),
        destination_display: "Low Earth Orbit".into(),
        payload_kg: 600.0,
        payment_per_mission: 20_000_000.0,
        missions_total: 4,
        missions_issued: 0,
        missions_missed: 0,
        next_issue_date: today.add_months(2),
        interval_days: 60,
        status: CampaignStatus::Soliciting {
            bid_deadline: today.add_months(1),
            budget_ceiling_per_mission: 25_000_000.0,
            player_bid: None,
        },
    });
    // Its launches are long over.
    game.scenes.clear();
    App::new(game)
}

/// A designer state holding the bot's two-stage design.
fn designer_state(app: &App) -> Box<RocketDesignerState> {
    let rp = &app.game.player_company.rocket_projects[0];
    let pid = app.game.player_company.engine_projects[0].project_id;
    let mut state = Box::new(RocketDesignerState::new("Smoke Design".into()));
    for group in &rp.design.stage_groups {
        state.push_new_group(group[0].clone(), crate::ui::EngineSource::PlayerDesign(pid));
    }
    state
}

/// Every modal the fixture can reach, named.
fn modes(app: &App, bid_basis: crate::game_state::BidBasis) -> Vec<(&'static str, InputMode)> {
    let company = &app.game.player_company;
    let epid = company.engine_projects[0].project_id;
    let rpid = company.reactor_projects[0].project_id;
    let rocket_ref = crate::company::ProjectRef::Rocket(company.rocket_projects[0].project_id);
    let effects = company.retirement_plan(rocket_ref).expect("a rocket can be retired");
    let locations: Vec<(&'static str, &'static str)> = crate::location::DELTA_V_MAP.locations()
        .iter().map(|l| (l.id, l.display_name)).collect();
    let record = company.launch_history.first().cloned().expect("fixture premise: a launch happened");
    let inventory_item = company.manufacturing.inventory.rockets[0].item_id;
    let campaign_id = app.game.active_campaigns[0].id;
    let state = || designer_state(app);
    vec![
        ("help", InputMode::Help { tab: Tab::Overview }),
        ("designer help", InputMode::designer_with(state(), DesignerSubMode::Help)),
        ("designer variant", InputMode::designer(Box::new(RocketDesignerState::variant_of(
            &company.rocket_projects[0], "Smoke B".into(), company,
        )))),
        ("intro", InputMode::Intro),
        ("guide first", InputMode::Guide { achieved: None, next: crate::guide::StepId::FirstEngine }),
        ("guide step", InputMode::Guide {
            achieved: Some(crate::guide::StepId::PlaceBid), next: crate::guide::StepId::AwaitAward,
        }),
        ("guide graduate", InputMode::Guide {
            achieved: Some(crate::guide::StepId::Launch), next: crate::guide::StepId::Graduate,
        }),
        ("guide stop", InputMode::GuideStop { achieved: None, next: crate::guide::StepId::FirstEngine }),
        ("engine editor", InputMode::EngineEditor { project_id: epid, cursor: 1, state: None }),
        ("engine editor from designer", InputMode::EngineEditor { project_id: epid, cursor: 1, state: Some(state()) }),
        ("engine name", InputMode::EngineEditorField {
            project_id: epid, cursor: 0, field: EditorField::Name, buffer: "Nam".into(), state: None,
        }),
        ("engine size", InputMode::EngineEditorField {
            project_id: epid, cursor: 3, field: EditorField::Size, buffer: "1500".into(), state: None,
        }),
        ("reactor editor", InputMode::ReactorEditor { project_id: rpid, cursor: 0 }),
        ("reactor name", InputMode::ReactorEditorField {
            project_id: rpid, cursor: 0, field: EditorField::Name, buffer: "R".into(),
        }),
        ("reactor scale", InputMode::ReactorEditorField {
            project_id: rpid, cursor: 1, field: EditorField::Scale, buffer: "2".into(),
        }),
        ("third party", InputMode::SelectThirdParty { selected: 0 }),
        ("rocket name", InputMode::RocketName { buffer: "Smoke".into(), naming: crate::ui::Naming::New }),
        ("rename rocket", InputMode::RocketName {
            buffer: "Smoke".into(), naming: crate::ui::Naming::Rename(company.rocket_projects[0].project_id),
        }),
        ("report note", InputMode::ReportNote {
            buffer: "The ullage flaw fired but no screen shows it on the rocket or the engine".into(),
            back: None,
        }),
        ("bid entry", InputMode::BidEntry { contract_index: 0, buffer: "12".into(), basis: bid_basis }),
        ("bid rules", InputMode::BidRules { selected: 0 }),
        ("award history", InputMode::AwardHistory { scroll: 0 }),
        ("campaigns", InputMode::Campaigns { selected: 0 }),
        ("campaign bid", InputMode::CampaignBidEntry { campaign_id, selected: 0, buffer: "18".into(), basis: app.game.campaign_bid_basis(campaign_id) }),
        ("designer", InputMode::designer(state())),
        ("power editor", InputMode::designer_with(
            state(), DesignerSubMode::PowerEditor { group_index: 0, stage_index: 0, cursor: 0 },
        )),
        ("engine picker", InputMode::designer_with(state(), DesignerSubMode::pick(PickSlot::Append))),
        ("payload input", InputMode::designer_with(state(), DesignerSubMode::PayloadInput { buffer: "500".into() })),
        ("location picker", InputMode::designer_with(state(), DesignerSubMode::LocationPicker {
            target: LocationPickerTarget::LaunchSite, locations: locations.clone(), selected: 0,
        })),
        ("destination picker", InputMode::designer_with(state(), DesignerSubMode::LocationPicker {
            target: LocationPickerTarget::MissionDestination, locations: locations.clone(), selected: 3,
        })),
        ("launch manifest", InputMode::LaunchManifest {
            rocket_item_id: inventory_item, persist: false,
            contract_picks: (0..company.active_contracts.len()).map(|i| (i, false)).collect(),
            spacecraft_picks: Vec::new(), spacecraft_item_ids: Vec::new(), cursor: 0,
        }),
        ("scene", InputMode::Scene(Box::new(crate::ui::Playing::new(
            crate::scene::tests::scene(6, &[1], crate::scene::SceneEnding::Good("Away".into()), true), &app.game.balance.animation,
        )))),
        ("launch result", InputMode::LaunchResult { record: record.clone() }),
        ("landing result", InputMode::LandingResult { record: crate::launch::LandingRecord {
            date: record.launch_date, rocket_name: record.rocket_name.clone(), contract_id: record.contract_id,
            destination: "lunar_surface".into(), payload_kg: record.payload_kg,
            outcome: crate::launch::LandingOutcome::HardLanding { reason: "Landing leg damper bottoms out on touchdown".into() },
            flaws_activated: record.flaws_activated.clone(), reserve_kg: None,
        } }),
        ("fly select spacecraft", InputMode::FlySelectSpacecraft { selected: 0 }),
        ("remove spacecraft", InputMode::ConfirmRemoveSpacecraft { id: crate::game_state::SpacecraftId(1) }),
        ("rename spacecraft", InputMode::SpacecraftName { id: crate::game_state::SpacecraftId(1), buffer: "Old Faithful".into() }),
        ("dock small", InputMode::DockSelectSmall { selected: 0 }),
        ("dock large", InputMode::DockSelectLarge { small_idx: 0, candidates: vec![1], selected: 0 }),
        ("undock carrier", InputMode::UndockSelectCarrier { candidates: vec![0], selected: 0 }),
        ("undock payload", InputMode::UndockSelectPayload { carrier_idx: 0, payload_indices: vec![0], selected: 0 }),
        ("cargo pick", InputMode::CargoPick {
            title: "Transfer Cargo", selected: 0, rows: vec![crate::ui::CargoRow {
                label: "asteroid regolith (60 kg): Hopper → Returner".into(),
                action: crate::ui::CargoAction::PutOff { spacecraft: 0, docked: None, item: 0 },
            }],
        }),
        ("cargo mass", InputMode::CargoMass {
            spacecraft: 0, kind: crate::cargo::CargoKind::LunarRegolith, buffer: "60".into(),
        }),
        ("fly destination", InputMode::FlySelectDestination {
            spacecraft_index: 0,
            destinations: vec![("gto".into(), "Geostationary Transfer".into(), 2_440.0)],
            remaining_dv: 5_000.0, selected: 0,
        }),
        ("confirm retire", InputMode::ConfirmRetire { target: rocket_ref, effects }),
        ("script editor", InputMode::ScriptEditor {
            state: Box::new(crate::ui::ScriptEditorState::edit(&app.game, 0)),
        }),
        ("new script", InputMode::ScriptEditor {
            state: Box::new(crate::ui::ScriptEditorState::new("Mission 1".into())),
        }),
        ("script editor help", InputMode::ScriptEditor { state: Box::new(crate::ui::ScriptEditorState {
            sub: crate::ui::EditorSub::Help, ..crate::ui::ScriptEditorState::edit(&app.game, 0)
        }) }),
        ("leave script editor", InputMode::ConfirmLeave { back: Box::new(InputMode::ScriptEditor {
            state: Box::new(crate::ui::ScriptEditorState::edit(&app.game, 0)),
        }) }),
        ("leave designer", InputMode::ConfirmLeave { back: Box::new(InputMode::designer(state())) }),
        ("script editor verbs", InputMode::ScriptEditor { state: Box::new(crate::ui::ScriptEditorState {
            sub: crate::ui::EditorSub::Verb, ..crate::ui::ScriptEditorState::edit(&app.game, 0)
        }) }),
        ("mission launch", InputMode::MissionLaunch {
            state: Box::new(crate::ui::MissionLaunchState::new(&app.game, &company.mission_scripts[0])),
        }),
        ("mission run", InputMode::MissionRunDetail { id: app.game.mission_runs[0].id }),
        ("confirm delete script", InputMode::ConfirmDeleteScript { index: 0 }),
    ]
}

/// Every tab, every modal, both widths: nothing panics and every
/// screen draws something.
#[test]
fn every_tab_and_modal_renders_at_both_widths() {
    let mut app = rich_app();
    let sizes = [(80u16, 30u16), (120, 40)];
    let tabs = app.tabs();
    assert_eq!(tabs.len(), Tab::ALL.len(), "fixture premise: every tab is visible");
    for tab in tabs {
        app.active_tab = tab;
        app.selected_item = 0;
        app.input_mode = InputMode::Normal;
        for &(w, h) in &sizes {
            let screen = render(&app, w, h);
            assert!(screen.contains(tab.name()) || !screen.trim().is_empty(),
                "{tab:?} at {w} cols drew nothing");
        }
    }
    app.active_tab = Tab::Contracts;
    let bid_basis = app.game.bid_basis(0);
    let modes = modes(&app, bid_basis);
    for (name, mode) in modes {
        app.input_mode = mode;
        for &(w, h) in &sizes {
            let screen = render(&app, w, h);
            assert!(!screen.trim().is_empty(), "modal {name:?} at {w} cols drew nothing");
        }
    }
    // The launches tab, in flight panel, and the spacecraft roster
    // have the most arithmetic behind them; scroll through them too.
    app.input_mode = InputMode::Normal;
    app.active_tab = Tab::Launches;
    for item in 0..4 {
        app.selected_item = item;
        let _ = render(&app, 120, 40);
    }
    // And a few keys through the designer, which is where the last
    // regression was found.
    app.input_mode = InputMode::designer(designer_state(&app));
    for key in [KeyCode::Down, KeyCode::Char('v'), KeyCode::Char('b'), KeyCode::Esc, KeyCode::Char('?')] {
        app.handle_key(key);
        let _ = render(&app, 120, 40);
    }
    assert!(matches!(app.input_mode, InputMode::RocketDesigner { sub: DesignerSubMode::Help, .. }));
    app.handle_key(KeyCode::Char('z'));
    assert!(matches!(app.input_mode, InputMode::RocketDesigner { sub: DesignerSubMode::Main, .. }),
        "any key closes the designer's help back into the designer");
}

/// The designer's sub-modals draw over the designer, not over the tabs
/// behind it (17_4_UI.md Q1), and so does the engine editor opened from
/// the designer's picker: the designer's title is still on screen under
/// each of them.
#[test]
fn designer_sub_modals_draw_over_the_designer() {
    let app0 = rich_app();
    let mut app = rich_app();
    let epid = app.game.player_company.engine_projects[0].project_id;
    let locations: Vec<(&'static str, &'static str)> = crate::location::DELTA_V_MAP.locations()
        .iter().map(|l| (l.id, l.display_name)).collect();
    let title = "Rocket Designer: \"Smoke Design\"";
    let subs = vec![
        ("engine picker", DesignerSubMode::pick(PickSlot::Append)),
        ("payload input", DesignerSubMode::PayloadInput { buffer: "500".into() }),
        ("location picker", DesignerSubMode::LocationPicker {
            target: LocationPickerTarget::LaunchSite, locations, selected: 0,
        }),
        ("power editor", DesignerSubMode::PowerEditor { group_index: 0, stage_index: 0, cursor: 0 }),
        ("landing editor", DesignerSubMode::LandingEditor { group_index: 0, stage_index: 0, cursor: 1 }),
        ("help", DesignerSubMode::Help),
    ];
    for (name, sub) in subs {
        app.input_mode = InputMode::designer_with(designer_state(&app0), sub);
        let screen = render(&app, 120, 40);
        assert!(screen.contains(title), "{name}: the designer should be drawn behind it");
    }
    for (name, mode) in [
        ("engine editor", InputMode::EngineEditor { project_id: epid, cursor: 0, state: Some(designer_state(&app0)) }),
        ("engine name", InputMode::EngineEditorField {
            project_id: epid, cursor: 0, field: EditorField::Name, buffer: "N".into(), state: Some(designer_state(&app0)),
        }),
    ] {
        app.input_mode = mode;
        let screen = render(&app, 120, 40);
        assert!(screen.contains(title), "{name} from the designer: the designer should be drawn behind it");
    }
    // And a standalone engine editor does not drag the designer in.
    app.input_mode = InputMode::EngineEditor { project_id: epid, cursor: 0, state: None };
    assert!(!render(&app, 120, 40).contains(title));
}

/// The power editor sizes panels for the far end of the mission: a new
/// one is, and `[A]` brings an old one up to it. At 80 columns too.
#[test]
fn the_power_editor_sizes_panels_for_the_destination() {
    let mut app = rich_app();
    let mut state = designer_state(&app);
    state.launch_from = "earth_surface";
    state.destination = "mars_surface";
    let (gi, au) = (state.stage_groups.len() - 1, state.dimmest_end().1);
    assert_eq!(au, 1.52);
    state.stage_groups[gi][0].power_sources =
        vec![crate::power::solar_panel_for_stage_demand(&state.stage_groups[gi][0])];
    app.input_mode = InputMode::designer_with(state, DesignerSubMode::PowerEditor { group_index: gi, stage_index: 0, cursor: 0 });
    for (width, height) in [(80, 24), (120, 40)] {
        let screen = render(&app, width, height);
        assert!(screen.contains("1.52 AU"), "{screen}");
        assert!(screen.contains("short of idle demand"), "{screen}");
        assert!(screen.contains("[A] Auto-size"), "{screen}");
        assert!(screen.contains("[Esc] Back"), "{screen}");
    }
    app.handle_key(KeyCode::Char('a'));
    assert!(!render(&app, 120, 40).contains("short of idle demand"));
    let InputMode::RocketDesigner { state, .. } = &app.input_mode else { panic!("still in the designer") };
    let stage = &state.stage_groups[gi][0];
    assert_eq!(stage.power_sources.len(), 1);
    assert!((stage.supply_w(au) - stage.housekeeping_w()).abs() < 1e-6);
    // The designer behind it says the top stage now lasts out there.
    app.handle_key(KeyCode::Esc);
    let screen = render(&app, 120, 40);
    assert!(screen.contains("Top stage alone at Mars Surface, 1.52 AU: endurance indefinite"), "{screen}");
}

/// Every guide popup shows the whole of the step's name — the long ones
/// wrap instead of running off the box — at 80 columns as well as 120.
#[test]
fn guide_titles_wrap_instead_of_overflowing() {
    use crate::guide::StepId;
    use crate::ui::next_steps::guided_steps;
    let mut app = rich_app();
    for s in guided_steps() {
        app.input_mode = InputMode::Guide { achieved: Some(StepId::FirstEngine), next: s.id };
        let title = (s.text)(&app.game);
        let last_word = title.split_whitespace().last().unwrap();
        for (w, h) in [(80u16, 30u16), (120, 40)] {
            let screen = render(&app, w, h);
            assert!(screen.contains(last_word),
                "{:?} at {w} cols: the end of {title:?} is cut off", s.id);
        }
    }
}

/// The designer's column headings sit over their figures: the heading
/// row and a stage row put `Burn` and the stage's burn time in the same
/// column (26_TODO_SWEEP.md §2 — the ⌀ and material columns were
/// missing from the heading, so everything from Burn on was two words
/// out).
#[test]
fn the_designer_headings_sit_over_their_columns() {
    let mut app = rich_app();
    app.input_mode = InputMode::designer_with(designer_state(&app), DesignerSubMode::Main);
    let screen = render(&app, 120, 40);
    let header = screen.lines().find(|l| l.contains("Eff dV")).expect("the heading row");
    let col = |line: &str, needle: &str| line.find(needle).map(|b| line[..b].chars().count());
    let burn_col = col(header, "Burn").expect("Burn heading");
    let twr_col = col(header, "TWR").expect("TWR heading");
    // The first stage row: starts with the S1 label and ends in a TWR.
    let row = screen.lines().find(|l| l.contains(" S1 ") && l.contains("⌀")).expect("a stage row");
    let cells: Vec<(usize, &str)> = {
        let mut out = Vec::new();
        let mut i = 0;
        for word in row.split(' ') {
            if !word.is_empty() { out.push((i, word)); }
            i += word.chars().count() + 1;
        }
        out
    };
    // The burn figure ends where the heading ends (both right-aligned).
    let ends_at = |start: usize, word: &str| start + word.chars().count();
    let burn = cells.iter().find(|(start, w)| ends_at(*start, w) == burn_col + 4)
        .unwrap_or_else(|| panic!("Burn heading over the burn figure: {header:?} / {row:?}"));
    assert!(burn.1.ends_with('s') || burn.1.ends_with('d'), "a burn time under Burn: {:?}", burn.1);
    let twr = cells.iter().find(|(start, w)| ends_at(*start, w) == twr_col + 3)
        .unwrap_or_else(|| panic!("TWR heading over the TWR figure: {header:?} / {row:?}"));
    assert!(twr.1.parse::<f64>().is_ok(), "a ratio under TWR: {:?}", twr.1);
}

/// Wherever the cursor is in a list too long for its dialog, the entry
/// under it is on screen, and so are the keys.
#[test]
fn long_lists_follow_the_cursor() {
    let mut app = rich_app();
    let first = app.game.spacecraft[0].clone();
    for i in 0..30 {
        app.game.spacecraft.push(crate::game_state::Spacecraft {
            id: crate::game_state::SpacecraftId(1_000 + i), name: format!("Craft-{i:02}"), ..first.clone()
        });
    }
    let n = app.game.spacecraft.len();
    let destinations: Vec<(String, String, f64)> = (0..n)
        .map(|i| (format!("d{i}"), app.game.spacecraft[i].name.clone(), 100.0)).collect();
    let all: Vec<usize> = (0..n).collect();
    for selected in [0, n / 2, n - 1] {
        let name = app.game.spacecraft[selected].name.clone();
        let modes = [
            ("fly", InputMode::FlySelectSpacecraft { selected }),
            ("fly to", InputMode::FlySelectDestination {
                spacecraft_index: 0, destinations: destinations.clone(), remaining_dv: 5_000.0, selected,
            }),
            ("dock", InputMode::DockSelectSmall { selected }),
            ("dock onto", InputMode::DockSelectLarge { small_idx: 0, candidates: all.clone(), selected }),
            ("undock from", InputMode::UndockSelectCarrier { candidates: all.clone(), selected }),
        ];
        for (what, mode) in modes {
            app.input_mode = mode;
            for (w, h) in [(80, 24), (120, 40)] {
                let screen = render(&app, w, h);
                assert!(screen.lines().any(|l| l.contains("▶") && l.contains(&name)), "{what} {name} at {h}:\n{screen}");
                assert!(screen.contains("[Esc] Cancel"), "{what} at {h}:\n{screen}");
            }
        }
    }
}

/// The Launches tab goes down with its cursor, and by the page to what
/// is below it.
#[test]
fn the_launches_tab_scrolls() {
    let mut app = rich_app();
    app.active_tab = Tab::Launches;
    app.focused_pane = crate::ui::FocusedPane::Content;
    let rocket = app.game.player_company.manufacturing.inventory.rockets[0].clone();
    for i in 0..30 {
        app.game.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
            item_id: crate::manufacturing::InventoryItemId(10_000 + i), ..rocket.clone()
        });
    }
    let marked = |app: &App| render(app, 80, 24).lines().any(|l| l.contains("▶ "));
    assert!(!render(&app, 80, 24).contains("Launch History"));
    for _ in 0..30 {
        app.handle_key(KeyCode::Down);
        assert!(marked(&app), "row {} is off the screen", app.selected_item);
    }
    for _ in 0..20 {
        app.handle_key(KeyCode::PageDown);
    }
    let screen = render(&app, 80, 24);
    assert!(!screen.contains("[PgDn] more"), "{screen}");
    app.handle_key(KeyCode::Up);
    assert!(marked(&app), "moving the cursor comes back to it");
}
