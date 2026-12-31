pub mod cursor;
pub mod draw;
pub mod keys;
mod leave;
pub mod next_steps;
pub mod text_field;
mod cargo;
mod designer;
mod editors;
mod draft;
mod guide;
mod missions;
mod modals;
mod scene;
mod script_editor;
mod tabs;
#[cfg(test)]
mod render_smoke;

use cursor::{clamp_cursor, cursor_down, cursor_up};

pub use guide::next_after;
pub use designer::{DesignerMode, DesignerSubMode, EnginePick, PickSlot, RocketDesignerState};
pub use cargo::{CargoAction, CargoRow};
pub use missions::MissionLaunchState;
pub use scene::Playing;
use scene::Show;
pub use draft::DraftSession;
pub use script_editor::{EditorPane, EditorSub, NewDraft, Planning, ScriptEditorState};

use std::io;
use std::time::{Duration, Instant};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen,
    disable_raw_mode, enable_raw_mode,
};
use ratatui::prelude::*;
use crate::engine::{EngineCycle, EngineDesign};
use crate::engine_project::{EngineDesignStatus, EngineSource, PropellantPreset};
use crate::game_state::{GameSpeed, GameState};
use crate::guide::StepId;
use crate::location::DELTA_V_MAP;
use crate::project::{ProjectKind, ProjectRef};
use crate::rocket_project::RocketDesignStatus;
use crate::save;
use crate::stage::{Stage, StageId};

/// What the help modal is describing: a tab, or the rocket designer
/// (whose help is one of its own sub-modes, so its state stays put).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpScope {
    Tab(Tab),
    RocketDesigner,
    ScriptEditor,
}

/// A dollar amount as the `$M` text a bid field holds: two decimals
/// with trailing zeros dropped, so $21,500,000 reads "21.5".
pub fn millions_text(amount: f64) -> String {
    let s = format!("{:.2}", amount / 1_000_000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl InputMode {
    /// The rocket designer with nothing open over it.
    pub fn designer(state: Box<RocketDesignerState>) -> InputMode {
        InputMode::RocketDesigner { state, sub: DesignerSubMode::Main }
    }

    /// The rocket designer with `sub` open over it.
    pub fn designer_with(state: Box<RocketDesignerState>, sub: DesignerSubMode) -> InputMode {
        InputMode::RocketDesigner { state, sub }
    }
}

/// Which pane has keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusedPane {
    Sidebar,
    Content,
}

/// Available tabs in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Engines,
    Reactors,
    Rockets,
    Manufacturing,
    Contracts,
    Launches,
    Missions,
    Finance,
    Events,
}

impl Tab {
    pub const ALL: &[Tab] = &[
        Tab::Overview, Tab::Engines, Tab::Reactors,
        Tab::Rockets, Tab::Manufacturing, Tab::Contracts,
        Tab::Launches, Tab::Missions, Tab::Finance, Tab::Events,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Engines => "Engines",
            Tab::Reactors => "Reactors",
            Tab::Rockets => "Rockets",
            Tab::Manufacturing => "Mfg",
            Tab::Contracts => "Contracts",
            Tab::Launches => "Launches",
            Tab::Missions => "Missions",
            Tab::Finance => "Finance",
            Tab::Events => "Events",
        }
    }

    /// Whether this tab uses a list-style selection (vs scrollable content).
    pub fn is_list_tab(&self) -> bool {
        matches!(self, Tab::Engines | Tab::Reactors | Tab::Rockets
            | Tab::Manufacturing | Tab::Contracts | Tab::Launches | Tab::Missions)
    }
}

/// How long the paused game waits for a keypress before looping. Long
/// enough that idling costs nothing, short enough that the UI still feels
/// immediate.
const PAUSED_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// The same while a scene plays: 25 frames a second.
const SCENE_FRAME: Duration = Duration::from_millis(40);

/// How long to block waiting for input before the main loop comes round
/// again.
///
/// Paused, there is no tick to be late for, so wait the whole interval.
/// Running, wait only what is left until the next tick falls due.
///
/// Subtracting a stale `last_tick` in the paused case was a busy loop:
/// nothing resets it while the clock is stopped, so the elapsed time grows
/// past the interval, `saturating_sub` floors the timeout at zero, and the
/// loop spins at full speed redrawing — pinning a core and starving input
/// handling behind a redraw it does thousands of times a second.
fn input_timeout(
    speed: GameSpeed, tick_rate: Duration, since_last_tick: Duration,
) -> Duration {
    if speed == GameSpeed::Paused {
        tick_rate
    } else {
        tick_rate.saturating_sub(since_last_tick)
    }
}

/// The typed fields of the engine and reactor editors: a free text
/// name, an engine's size (typed in its headline unit: kN, kW or m²)
/// and a reactor's scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorField {
    Name,
    Size,
    Scale,
}

impl EditorField {
    pub fn kind(self) -> text_field::FieldKind {
        match self {
            EditorField::Name => text_field::FieldKind::Text,
            EditorField::Size | EditorField::Scale => text_field::FieldKind::Number,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EditorField::Name => "Name",
            EditorField::Size => "Size",
            EditorField::Scale => "Scale",
        }
    }
}

/// Modal input state for new engine design flow.
#[derive(Debug, Clone)]
pub enum InputMode {
    Normal,
    /// Keybinding reference for the tab that was open. (The designer's
    /// help is `RocketDesigner { sub: Help }`.)
    Help { tab: Tab },
    /// The guided start's popup: the step just done (none on the very
    /// first) and the one being introduced.
    Guide { achieved: Option<StepId>, next: StepId },
    /// "Stop the guide?" — Y stops, anything else returns to the popup.
    GuideStop { achieved: Option<StepId>, next: StepId },
    /// One-screen orientation, shown once at the start of a new game.
    /// Dismissed by any key and never shown again — it is not stored in
    /// the save, so it cannot reappear on load.
    Intro,
    /// Non-linear engine editor — edits an existing EngineProject in
    /// place. The cursor walks a fixed field list; each field has its
    /// own interaction (Left/Right cycles, +/- adjusts scale, Enter
    /// opens a text sub-modal for name or scale). Only opened from
    /// inside the rocket designer; the designer state travels with the
    /// editor and is restored on Esc.
    /// `state` is `Some` when opened from the rocket designer (Esc
    /// returns there, edits sync to the stage clone); `None` when opened
    /// standalone from the Engines pane (Esc cancels the draft, `d`
    /// commits it).
    EngineEditor {
        project_id: crate::engine_project::EngineProjectId,
        cursor: usize,
        state: Option<Box<RocketDesignerState>>,
    },
    /// Typing into one of the engine editor's fields (name or scale);
    /// `cursor` is the editor row to return to.
    EngineEditorField {
        project_id: crate::engine_project::EngineProjectId,
        cursor: usize,
        field: EditorField,
        buffer: String,
        state: Option<Box<RocketDesignerState>>,
    },
    /// Standalone reactor editor — opened from the Reactors pane.
    /// Operates on an existing `ReactorProject` by id; the new-design
    /// flow seeds a `Proposed` project first so cancelling can delete it
    /// cleanly. Cursor: 0 = name, 1 = scale.
    ReactorEditor {
        project_id: crate::reactor_project::ReactorProjectId,
        cursor: usize,
    },
    /// Typing into one of the reactor editor's fields (name or scale).
    ReactorEditorField {
        project_id: crate::reactor_project::ReactorProjectId,
        cursor: usize,
        field: EditorField,
        buffer: String,
    },
    /// Selecting from third-party catalog.
    SelectThirdParty { selected: usize },
    /// Typing rocket name.
    RocketName { buffer: String, naming: Naming },
    /// F12: the player describes what went wrong before the report is
    /// written. `back` is the modal F12 was pressed over, restored after
    /// (`None` when it was pressed from the main screen).
    ReportNote { buffer: String, back: Option<Box<InputMode>> },
    /// Entering a sealed bid (in $M) on an available solicitation.
    BidEntry { contract_index: usize, buffer: String, basis: crate::game_state::BidBasis },
    /// Editing standing per-market bid rules (enable + margin). The
    /// rule engine auto-bids marginal cost × (1 + margin) daily.
    BidRules { selected: usize },
    /// Browsing observed award outcomes (price-discovery history).
    AwardHistory { scroll: usize },
    /// Browsing anchor-customer programs; Enter/B on a soliciting one
    /// opens block-bid entry. Auto-opens when a liftable program is
    /// announced (the announcement pauses the game).
    Campaigns { selected: usize },
    /// Entering a sealed block bid (per-mission price in $M) on a
    /// soliciting campaign. Esc returns to the programs list.
    CampaignBidEntry {
        basis: crate::game_state::BidBasis,
        campaign_id: crate::contract::CampaignId,
        selected: usize,
        buffer: String,
    },
    /// The rocket designer, full screen, with whatever it has opened
    /// over itself. The design in progress lives here and nowhere else;
    /// every sub-mode draws over the designer.
    RocketDesigner {
        state: Box<RocketDesignerState>,
        sub: DesignerSubMode,
    },
    /// Building the launch manifest: pick contracts and/or inventory
    /// rockets (as Spacecraft payloads) to fly together. Empty manifest =
    /// test launch to LEO.
    LaunchManifest {
        rocket_item_id: crate::manufacturing::InventoryItemId,
        persist: bool,
        /// Which of `player_company.active_contracts` are on offer, by
        /// index, and whether each is picked.
        contract_picks: Vec<(usize, bool)>,
        /// Parallel to inventory rockets *excluding* the carrier (the
        /// rocket whose `rocket_item_id` matches the carrier's). The UI
        /// rebuilds this list to skip the carrier so the player can't pick
        /// it as its own payload.
        spacecraft_picks: Vec<bool>,
        /// Item ids for the rockets in `spacecraft_picks`, in order.
        spacecraft_item_ids: Vec<crate::manufacturing::InventoryItemId>,
        /// Row in the merged manifest (contracts then spacecraft).
        cursor: usize,
    },
    /// Playing back something risky, full screen (30_ANIMATIONS.md).
    Scene(Box<Playing>),
    /// Showing launch result.
    LaunchResult {
        record: crate::launch::LaunchRecord,
    },
    /// Showing how a landing went, the day it happened.
    LandingResult {
        record: crate::launch::LandingRecord,
    },
    /// Selecting which spacecraft to fly.
    FlySelectSpacecraft {
        selected: usize,
    },
    /// Step 1 of docking: pick the spacecraft that will become a payload.
    DockSelectSmall {
        selected: usize,
    },
    /// Step 2 of docking: pick the carrier to dock onto. `candidates` is
    /// the list of fleet indices (other spacecraft at the same location
    /// as the small one).
    DockSelectLarge {
        small_idx: usize,
        candidates: Vec<usize>,
        selected: usize,
    },
    /// Step 1 of undocking: pick which carrier to remove a payload from.
    /// Only carriers with at least one Spacecraft payload are considered.
    UndockSelectCarrier {
        candidates: Vec<usize>,
        selected: usize,
    },
    /// Step 2 of undocking: pick which payload (by index into
    /// carrier.payloads) to release. Only `Payload::Spacecraft` items
    /// are surfaced.
    UndockSelectPayload {
        carrier_idx: usize,
        payload_indices: Vec<usize>,
        selected: usize,
    },
    /// Loading, moving or putting off cargo by hand: one list of what
    /// can be done (28_2_DOCKING_AND_CARGO.md §3.2.1).
    CargoPick {
        title: &'static str,
        rows: Vec<CargoRow>,
        selected: usize,
    },
    /// Typing how much of a cargo of our own to load.
    CargoMass {
        spacecraft: usize,
        kind: crate::cargo::CargoKind,
        buffer: String,
    },
    /// Selecting destination for a spacecraft flight.
    FlySelectDestination {
        spacecraft_index: usize,
        destinations: Vec<(String, String, f64)>, // (location_id, display_name, dv_cost)
        remaining_dv: f64,
        selected: usize,
    },
    /// Writing a mission script, full screen.
    ScriptEditor {
        state: Box<ScriptEditorState>,
    },
    /// Choosing who flies and whose cargo goes before a mission script
    /// is launched.
    MissionLaunch {
        state: Box<missions::MissionLaunchState>,
    },
    /// A launched mission: its steps, and where everything is.
    MissionRunDetail {
        id: crate::mission::MissionRunId,
    },
    /// "Leave without saving?" over an editor with something to lose:
    /// `Y` leaves, anything else goes back to it.
    ConfirmLeave { back: Box<InputMode> },
    /// "Are you sure?" before removing a spacecraft
    /// (29_SPACECRAFT_UI.md §4).
    ConfirmRemoveSpacecraft { id: crate::game_state::SpacecraftId },
    /// Typing a spacecraft's new name.
    SpacecraftName { id: crate::game_state::SpacecraftId, buffer: String },
    /// "Are you sure?" before deleting the script at this row.
    ConfirmDeleteScript {
        index: usize,
    },
    /// "Are you sure?" before retiring a design. Holds the target's *id*
    /// rather than its pane row, so a day tick landing while the prompt
    /// is open can't redirect it at whatever slid into that slot.
    ///
    /// `effects` is the plan computed when the prompt opened — the same
    /// decisions `Company::retire` will apply, so what the player reads
    /// is what they get.
    ConfirmRetire {
        target: crate::company::ProjectRef,
        effects: crate::company::RetirementEffects,
    },
}

/// Which rocket design a name is being typed for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Naming {
    /// A new one; the designer opens on it next.
    New,
    /// A variant of this one; the same.
    Variant(crate::rocket_project::RocketProjectId),
    /// This one, which exists.
    Rename(crate::rocket_project::RocketProjectId),
}

/// Which RocketDesignerState field a location picker should update.
#[derive(Debug, Clone, Copy)]
pub enum LocationPickerTarget {
    LaunchSite,
    MissionDestination,
    /// The mission destination again, picked from the surfaces alone
    /// out of the landing editor of stage (`group_index`, `stage_index`),
    /// which the pick returns to (25_2_EDL_CORE.md §5.2).
    LandingSite { group_index: usize, stage_index: usize },
}

/// The terminal every screen in the game draws to.
pub type Tui = Terminal<CrosstermBackend<io::Stdout>>;

/// Run `body` inside raw mode on the alternate screen, and restore the
/// terminal afterwards — on a clean return, an error, *or* a panic. A
/// panic is re-raised once the terminal is back, so callers that want
/// to report it can catch it outside this call and print to a screen
/// the player can see.
pub fn with_terminal<T>(body: impl FnOnce(&mut Tui) -> io::Result<T>) -> io::Result<T> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let caught = std::panic::catch_unwind(
        std::panic::AssertUnwindSafe(|| body(&mut terminal)),
    );

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();

    match caught {
        Ok(result) => result,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// Application state wrapping the game and UI concerns.
pub struct App {
    pub game: GameState,
    pub running: bool,
    pub active_tab: Tab,
    pub focused_pane: FocusedPane,
    pub content_scroll: usize,
    pub status_message: Option<String>,
    pub input_mode: InputMode,
    /// Selected item index in content pane (for engines list).
    pub selected_item: usize,
    /// Speed before entering a modal, so we can restore on exit.
    pub pre_modal_speed: Option<GameSpeed>,
    /// The scenes still to play, and what comes after them.
    show: Option<Show>,
}

/// Step through a slice of values, wrapping at either end. Direction
/// is forward when `forward` is true, backward otherwise.
fn wrap_cycle<T: Copy + PartialEq>(values: &[T], current: T, forward: bool) -> Option<T> {
    let i = values.iter().position(|v| *v == current)?;
    let n = values.len();
    if n == 0 { return None; }
    let next = if forward { (i + 1) % n } else { (i + n - 1) % n };
    Some(values[next])
}

impl App {
    pub fn new(game: GameState) -> Self {
        App {
            game,
            running: true,
            active_tab: Tab::Overview,
            focused_pane: FocusedPane::Sidebar,
            content_scroll: 0,
            status_message: None,
            input_mode: InputMode::Normal,
            selected_item: 0,
            pre_modal_speed: None,
            show: None,
        }
    }

    /// Same, but opens on the one-screen orientation. Used for a fresh
    /// company; loading a save skips it.
    pub fn new_game(game: GameState) -> Self {
        let mut app = App::new(game);
        app.input_mode = match app.game.guide {
            // The guide's first popup carries the orientation itself.
            Some(g) => InputMode::Guide { achieved: None, next: g.current },
            None => InputMode::Intro,
        };
        app.game.speed = GameSpeed::Paused;
        app
    }

    /// Save current speed and pause the game when entering a modal.
    fn enter_modal(&mut self, mode: InputMode) {
        self.pre_modal_speed = Some(self.game.speed);
        self.game.speed = GameSpeed::Paused;
        self.input_mode = mode;
    }

    /// Restore the speed saved before entering a modal.
    fn exit_modal(&mut self) {
        self.input_mode = InputMode::Normal;
        if let Some(s) = self.pre_modal_speed.take() {
            self.game.speed = s;
        }
    }

    pub fn current_tab(&self) -> Tab {
        self.active_tab
    }

    /// The tabs the sidebar shows, in order: every tab, except that
    /// Reactors waits for the fission reactor technology — there is
    /// nothing to design or install until then.
    pub fn tabs(&self) -> Vec<Tab> {
        let reactors = self.game.tech_unlocked(crate::technology::TECH_FISSION_REACTOR);
        Tab::ALL.iter().copied()
            .filter(|t| *t != Tab::Reactors || reactors)
            .collect()
    }

    /// Move the sidebar selection `step` tabs along the visible list,
    /// stopping at either end; the content pane starts over.
    fn step_tab(&mut self, step: isize) {
        let tabs = self.tabs();
        let here = tabs.iter().position(|t| *t == self.active_tab).unwrap_or(0) as isize;
        let there = (here + step).clamp(0, tabs.len() as isize - 1) as usize;
        if tabs[there] != self.active_tab {
            self.active_tab = tabs[there];
            self.content_scroll = 0;
            self.selected_item = 0;
        }
    }

    /// Run the main application loop.
    pub fn run(&mut self) -> io::Result<()> {
        crate::report::install_hook();

        // `with_terminal` has already given the terminal back by the time
        // a panic reaches here, so the report below is printed somewhere
        // the player can actually read it. See `report.rs`.
        let caught = std::panic::catch_unwind(
            std::panic::AssertUnwindSafe(|| with_terminal(|terminal| self.main_loop(terminal))),
        );

        match caught {
            Ok(result) => result,
            Err(_) => {
                let panic_text = crate::report::take_panic_text()
                    .unwrap_or_else(|| "panic with no captured message".into());
                eprint!("{}", crate::report::handle_panic(&self.game, &panic_text));
                Err(io::Error::other("the game hit a bug and stopped"))
            }
        }
    }

    fn main_loop(&mut self, terminal: &mut Tui) -> io::Result<()> {
        let mut last_tick = Instant::now();
        let mut last_frame = Instant::now();

        while self.running {
            self.advance_scene(last_frame.elapsed());
            last_frame = Instant::now();
            terminal.draw(|frame| draw::draw(frame, self))?;

            let tick_rate = if matches!(self.input_mode, InputMode::Scene(_)) {
                SCENE_FRAME // The clock is stopped while one plays
            } else if self.game.speed == GameSpeed::Paused {
                PAUSED_POLL_INTERVAL // Still responsive to input when paused
            } else {
                Duration::from_millis(self.game.speed.tick_ms())
            };

            let timeout = input_timeout(self.game.speed, tick_rate, last_tick.elapsed());

            if event::poll(timeout)? {
                if let Event::Key(key) = event::read()? {
                    if key.kind == KeyEventKind::Press {
                        self.handle_key(key.code);
                    }
                }
            }

            // Auto-advance when not paused
            if self.game.speed != GameSpeed::Paused && last_tick.elapsed() >= tick_rate {
                self.tick();
                last_tick = Instant::now();
            }
        }

        Ok(())
    }

    /// One game day and everything the UI does with it: the monthly
    /// autosave, the jump to the Events tab on critical news, the
    /// programs modal on a liftable announcement, and the guide's
    /// bookkeeping. Public so tests can drive the loop without a
    /// terminal.
    pub fn tick(&mut self) {
        let day_events = self.game.advance_day();
        // What the cursor was on may have flown off or been lost.
        self.keep_cursor_on_list();

        // Autosave at the top of each month. Saves are ~0.2 MB
        // at eight game-years and the log is ring-buffered, so
        // a monthly write costs nothing worth counting.
        if day_events.iter().any(|e| matches!(
            e, crate::event::GameEvent::MonthStart,
        )) {
            self.autosave();
        }

        // Everything else the day has to say waits for the scenes: it
        // would give away how they end.
        if !self.game.scenes.is_empty() {
            self.status_message = None;
        }
        self.show_scenes(day_events);
    }

    /// What the UI does with a day's events, once any scenes are over.
    fn after_day(&mut self, day_events: &[crate::event::GameEvent]) {
        // Switch to Events tab on critical events
        if day_events.iter().any(|e| e.importance() == crate::event::EventImportance::Critical) {
            self.active_tab = Tab::Events;
        }
        // A landing is the launch popup's counterpart: show how it
        // went the day it happened.
        if matches!(self.input_mode, InputMode::Normal)
            && day_events.iter().any(|e| matches!(
                e, crate::event::GameEvent::Landed { .. } | crate::event::GameEvent::LandingFailed { .. }
                | crate::event::GameEvent::BoosterRecovered { .. } | crate::event::GameEvent::BoosterLost { .. },
            ))
        {
            if let Some(record) = self.game.player_company.landing_history.last().cloned() {
                self.game.speed = crate::game_state::GameSpeed::Paused;
                self.enter_modal(InputMode::LandingResult { record });
            }
        }
        // A liftable program announcement already paused the
        // game; open the programs modal on it so the block-bid
        // decision is one keypress away.
        if matches!(self.input_mode, InputMode::Normal) {
            if let Some(crate::event::GameEvent::CampaignAnnounced { program, .. }) =
                day_events.iter().find(|e| matches!(
                    e,
                    crate::event::GameEvent::CampaignAnnounced { liftable: true, .. },
                ))
            {
                let selected = self.game.active_campaigns.iter()
                    .position(|c| c.name == *program)
                    .unwrap_or(0);
                self.enter_modal(InputMode::Campaigns { selected });
            }
        }
        self.guide_observe(day_events);
        self.guide_maybe_popup();
    }

    fn handle_key(&mut self, key: KeyCode) {
        self.handle_key_inner(key);
        if !self.game.scenes.is_empty() {
            self.show_scenes(Vec::new());
        }
        self.guide_after_input();
    }

    fn handle_key_inner(&mut self, key: KeyCode) {
        // F12 works over any screen: a bug is as likely to show in a
        // popup as on a tab, and the report should capture it there.
        if key == KeyCode::F(12) && !matches!(self.input_mode, InputMode::ReportNote { .. }) {
            self.open_report_note();
            return;
        }
        // Check if we're in an input mode first
        if !matches!(self.input_mode, InputMode::Normal) {
            self.handle_input_mode_key(key);
            return;
        }

        // Clear status message on any keypress
        self.status_message = None;

        match key {
            KeyCode::Char('q') => {
                // Autosave on the way out, so quitting is never the
                // thing that loses an hour of play.
                self.autosave();
                self.running = false;
            }
            KeyCode::Char('?') => {
                self.enter_modal(InputMode::Help {
                    tab: self.active_tab,
                });
            }
            KeyCode::Char(' ') => self.game.toggle_pause(),
            KeyCode::Char('1') => self.game.set_speed(GameSpeed::Normal),
            KeyCode::Char('2') => self.game.set_speed(GameSpeed::Fast),
            KeyCode::Char('3') => self.game.set_speed(GameSpeed::VeryFast),
            KeyCode::Char('s') => self.save_game(),

            KeyCode::Left => self.focused_pane = FocusedPane::Sidebar,
            KeyCode::Right => self.focused_pane = FocusedPane::Content,

            KeyCode::Up => self.handle_up(),
            KeyCode::Down => self.handle_down(),

            // Tab-specific action keys work regardless of focused pane
            _ => {
                self.handle_tab_key(key);
            }
        }
    }

    fn handle_tab_key(&mut self, key: KeyCode) {
        match self.current_tab() {
            Tab::Engines => self.handle_project_pane_key(ProjectKind::Engine, key),
            Tab::Reactors => self.handle_project_pane_key(ProjectKind::Reactor, key),
            Tab::Rockets => self.handle_project_pane_key(ProjectKind::Rocket, key),
            Tab::Manufacturing => self.handle_manufacturing_key(key),
            Tab::Contracts => self.handle_contracts_key(key),
            Tab::Launches => self.handle_launches_key(key),
            Tab::Missions => self.handle_missions_key(key),
            _ => {}
        }
    }

    /// How many rows the content pane of `tab` lists — the bound the
    /// cursor moves inside. Zero for the tabs that scroll text instead.
    /// Each list tab's rows come from the same collection its pane
    /// draws, in the same order.
    pub fn list_len_for(&self, tab: Tab) -> usize {
        let company = &self.game.player_company;
        match tab {
            // The visible (non-Proposed) count: selected_item indexes
            // the displayed list.
            Tab::Engines => company.visible_engine_projects().count(),
            Tab::Reactors => company.visible_reactor_projects().count(),
            Tab::Rockets => company.visible_rocket_projects().count(),
            // The cursor walks the drawn tree, which holds one row per
            // order — same length, different order.
            Tab::Manufacturing => company.manufacturing.orders.len(),
            Tab::Contracts => self.game.available_contracts.len() + company.active_contracts.len(),
            Tab::Launches => company.manufacturing.inventory.rockets.len() + self.game.mission_runs.len()
                + self.game.spacecraft.len(),
            Tab::Missions => company.mission_scripts.len(),
            _ => 0,
        }
    }

    /// Back onto the list after something left it.
    fn keep_cursor_on_list(&mut self) {
        let len = self.list_len_for(self.current_tab());
        clamp_cursor(&mut self.selected_item, len);
    }

    fn handle_up(&mut self) {
        match self.focused_pane {
            FocusedPane::Sidebar => self.step_tab(-1),
            FocusedPane::Content => {
                if self.current_tab().is_list_tab() {
                    cursor_up(&mut self.selected_item);
                    self.content_scroll = 0;
                } else {
                    self.content_scroll = self.content_scroll.saturating_sub(1);
                }
            }
        }
    }

    fn handle_down(&mut self) {
        match self.focused_pane {
            FocusedPane::Sidebar => self.step_tab(1),
            FocusedPane::Content => {
                let tab = self.current_tab();
                if tab.is_list_tab() {
                    let len = self.list_len_for(tab);
                    cursor_down(&mut self.selected_item, len);
                    self.content_scroll = 0;
                } else {
                    self.content_scroll += 1;
                }
            }
        }
    }

    /// Write a rotating autosave, reporting failure rather than
    /// swallowing it — a player who thinks they're protected and isn't
    /// is worse off than one who knows.
    fn autosave(&mut self) {
        // Tests drive `tick()` through whole game-years; their monthly
        // autosaves must not land in the player's real save folder.
        if cfg!(test) {
            return;
        }
        if let Err(e) = save::autosave(&self.game) {
            self.status_message = Some(format!("Autosave failed: {e}"));
        }
    }

    /// F12: ask what went wrong, over whatever is on screen.
    fn open_report_note(&mut self) {
        let back = std::mem::replace(&mut self.input_mode, InputMode::Normal);
        if matches!(back, InputMode::Normal) {
            self.enter_modal(InputMode::ReportNote { buffer: String::new(), back: None });
        } else {
            // Already in a modal, so the game is already paused.
            self.input_mode = InputMode::ReportNote { buffer: String::new(), back: Some(Box::new(back)) };
        }
    }

    /// Leave the report prompt for whatever F12 was pressed over.
    pub(super) fn close_report_note(&mut self, back: Option<Box<InputMode>>) {
        match back {
            Some(mode) => self.input_mode = *mode,
            None => self.exit_modal(),
        }
    }

    /// Write a session report (F12) led by the player's `note`. Tells
    /// the player exactly where the report and its save went — a
    /// diagnostic they can't find is a diagnostic that doesn't exist.
    pub(super) fn write_report(&mut self, note: Option<&str>) {
        self.status_message = Some(match crate::report::write_session_report(&self.game, note) {
            Ok(written) => match written.save {
                Some(save) => format!(
                    "Report written to {} — attach the save too: {}",
                    written.report.display(), save.display(),
                ),
                None => format!("Report written to {} (the save could not be written)", written.report.display()),
            },
            Err(e) => format!("Could not write report: {e}"),
        });
    }

    fn save_game(&mut self) {
        let path = save::save_path(&self.game.player_company.name);
        match save::save_game(&self.game, &path) {
            Ok(()) => {
                self.status_message = Some(format!("Saved to {}", path.display()));
            }
            Err(e) => {
                self.status_message = Some(format!("Save failed: {}", e));
            }
        }
    }
}

#[cfg(test)]
mod loop_timing_tests {
    use super::*;

    /// The paused game must not busy-loop. `last_tick` is only reset when a
    /// day advances, so with the clock stopped it goes arbitrarily stale;
    /// subtracting it floored the poll timeout at zero and pinned a core.
    #[test]
    fn a_paused_game_waits_for_input_however_stale_the_clock_is() {
        let rate = PAUSED_POLL_INTERVAL;
        for stale in [
            Duration::from_millis(0),
            Duration::from_millis(99),
            Duration::from_millis(101),
            Duration::from_secs(60),
            Duration::from_secs(86_400),
        ] {
            assert_eq!(
                input_timeout(GameSpeed::Paused, rate, stale), rate,
                "paused, {stale:?} since the last tick: must still wait the \
                 full interval, not spin",
            );
        }
    }

    /// Running, the timeout is the time left until the tick falls due —
    /// that is what keeps the game to its chosen speed.
    #[test]
    fn a_running_game_waits_only_until_its_next_tick() {
        let rate = Duration::from_millis(250);
        assert_eq!(
            input_timeout(GameSpeed::Normal, rate, Duration::from_millis(0)),
            rate,
        );
        assert_eq!(
            input_timeout(GameSpeed::Normal, rate, Duration::from_millis(100)),
            Duration::from_millis(150),
        );
        // Overdue: don't wait at all, the tick is already late.
        assert_eq!(
            input_timeout(GameSpeed::Normal, rate, Duration::from_millis(400)),
            Duration::ZERO,
        );
    }
}

#[cfg(test)]
mod sidebar_tests {
    use super::*;
    use crate::technology::TECH_FISSION_REACTOR;

    fn unlock_fission(app: &mut App) {
        app.game.technologies.iter_mut()
            .find(|t| t.id == TECH_FISSION_REACTOR)
            .expect("fission reactor technology exists")
            .unlocked = true;
    }

    /// The Reactors tab waits for the fission reactor technology: a
    /// fresh game's sidebar has no reactors entry, and stepping down from
    /// Engines lands on Rockets; once the technology unlocks the tab is
    /// back between them.
    #[test]
    fn reactors_tab_appears_when_fission_unlocks() {
        let mut app = App::new(GameState::new("Sidebar".into(), 3));
        assert!(!app.tabs().contains(&Tab::Reactors), "premise: fission starts locked");
        assert_eq!(app.tabs().len(), Tab::ALL.len() - 1);

        app.focused_pane = FocusedPane::Sidebar;
        app.active_tab = Tab::Engines;
        app.handle_key(KeyCode::Down);
        assert_eq!(app.current_tab(), Tab::Rockets, "the hidden tab is skipped");
        app.handle_key(KeyCode::Up);
        assert_eq!(app.current_tab(), Tab::Engines);

        unlock_fission(&mut app);
        assert_eq!(app.tabs(), Tab::ALL.to_vec());
        app.handle_key(KeyCode::Down);
        assert_eq!(app.current_tab(), Tab::Reactors, "the tab is in its place once unlocked");
    }

    /// The sidebar stops at both ends and only resets the content pane
    /// when it actually moves.
    #[test]
    fn sidebar_stops_at_the_ends() {
        let mut app = App::new(GameState::new("Sidebar".into(), 3));
        app.focused_pane = FocusedPane::Sidebar;
        app.selected_item = 4;
        app.handle_key(KeyCode::Up);
        assert_eq!(app.current_tab(), Tab::Overview);
        assert_eq!(app.selected_item, 4, "no move, no reset");
        app.active_tab = Tab::Events;
        app.handle_key(KeyCode::Down);
        assert_eq!(app.current_tab(), Tab::Events);
    }
}
