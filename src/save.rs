use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::game_state::GameState;

/// List saved games as (company_name, full_path), sorted by modification time (newest first).
pub fn list_saves() -> Vec<(String, PathBuf)> {
    let dir = save_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut saves: Vec<(String, PathBuf, std::time::SystemTime)> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_stem()?.to_string_lossy().to_string();
            let mtime = e.metadata().ok()?.modified().ok()?;
            Some((name, path, mtime))
        })
        .collect();
    saves.sort_by_key(|&(_, _, mtime)| std::cmp::Reverse(mtime)); // newest first
    saves.into_iter().map(|(name, path, _)| (name, path)).collect()
}

/// Save game state to a JSON file.
pub fn save_game(state: &GameState, path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(state)
        .map_err(io::Error::other)?;
    fs::write(path, json)
}

/// Current save format version.
///
/// Bump this **in the same edit** as adding a `migrate` arm below.
/// Version 0 means "written before the field existed" — every save
/// from M1 through M4 deserializes as 0 via `#[serde(default)]`.
///
/// v1 (M5) introduced versioning itself and contains no format
/// changes: everything the old loader repaired turned out to be
/// state repair rather than format migration, and lives in
/// `sanitize`.
///
/// v2: revision queues address flaws and improvements by id instead of
/// by vec index, and improvements carry an `id`. See `migrate_json`.
///
/// v3: the nineteen per-kind project events (`FlawDiscovered`,
/// `RocketFlawDiscovered`, `ReactorFlawDiscovered`, …) in the event log
/// collapsed into one `Project { kind, name, event }`.
///
/// v4: an engine project's `spec.scale` (a multiple of its family's
/// default) became `spec.size`, the engine's size in its kind's natural
/// unit — throat area, input power or sail area (21_ENGINES.md step 3).
///
/// v5: kerosene and hypergolic expanders no longer exist; projects of
/// those families become gas generators (21_2_ENGINE_CYCLES.md step 4).
///
/// v11: docking takes a port; everything already in space has one
/// (28_2_DOCKING_AND_CARGO.md §1).
///
/// v12: a mission's contract slot says how its cargo comes aboard
/// (`start`) where it used to name the role (`aboard`), and a run keeps
/// track of where the cargo is (§3.2).
///
/// v13: a vehicle is numbered when it launches, and those already out
/// there are numbered in the order they left (29_SPACECRAFT_UI.md §2).
///
/// v14: a launch record holds every flyback booster
/// (`migrate_launch_boosters_to_v14`).
///
/// v15: batteries weigh what a pack does rather than its bare cells; the
/// ones fitted to designs are weighed again.
pub const SAVE_VERSION: u32 = 16;

/// Load game state from a JSON file, running any migrations the file
/// needs, then stamping it with the current version.
///
/// Shape changes are applied to the raw JSON *before* it is typed
/// (`migrate_json`), so a field that no longer exists in the Rust
/// types can still be read and converted. State repair that needs game
/// logic runs afterwards on the typed value (`sanitize`, `migrate`).
pub fn load_game(path: &Path) -> io::Result<GameState> {
    let json = fs::read_to_string(path)?;
    let invalid = |e: serde_json::Error| io::Error::new(io::ErrorKind::InvalidData, e);
    let mut raw: serde_json::Value = serde_json::from_str(&json).map_err(invalid)?;
    let from = raw.get("save_version").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    migrate_json(&mut raw, from);
    let mut state: GameState = serde_json::from_value(raw).map_err(invalid)?;

    sanitize(&mut state);
    migrate(&mut state, from);
    ensure_technologies(&mut state);
    // Saves from before the ledger, or written mid-month by an older
    // writer, may have no row for the current month yet.
    state.open_ledger_month();
    state.save_version = SAVE_VERSION;
    Ok(state)
}

/// Repairs that apply to *every* save, new or old, because they fix
/// states the game can legitimately be saved in — not format changes.
fn sanitize(state: &mut GameState) {
    // Sweep stale `Proposed` projects. These belong to a rocket-designer
    // session that was open when the game was saved (or that crashed
    // before finishing). They're hidden from the panes anyway and there
    // is no way to revive a sketch session, so drop them, all but the
    // drafts a saved mission script is planned with. (No draft rocket
    // uses a draft reactor: only a tested one can be installed.) This is
    // not a migration: a save written today can contain them.
    state.player_company.sweep_drafts();
    state.player_company.reactor_projects.retain(|rp|
        !matches!(rp.status, crate::reactor_project::ReactorDesignStatus::Proposed { .. })
    );

    // A world with competitors enabled but none present is incoherent
    // however it arose — a pre-M3 save that predates DinoSoar, or a
    // later one whose competitor list was emptied. DinoSoar joins as a
    // fresh company with the seeded realization it would have had at
    // that world's creation.
    //
    // This is deliberately *not* version-gated. Gating it on v0 broke
    // `competitor_survives_save_load`, which clears the list on a
    // current-version save — and that test is right: the repair is
    // about the state being inconsistent, not about the file being old.
    if state.competitors.is_empty() && state.balance.competitor.enabled {
        state.competitors.push(
            crate::competitor::realize_dinosoar(&state.seed, &state.balance),
        );
    }

    // A save from before markets existed gets the markets its seed
    // would always have realized — the same call a new game makes,
    // with the growth clock at the universal start date. (A serde
    // default cannot do this: it has no seed.)
    if state.markets.is_empty() {
        state.markets = crate::game_state::realize_world_markets(
            &state.seed, &state.balance, crate::calendar::GameDate::default_start(),
        );
    }

    // Spacecraft ids were minted from the rocket counter before they had
    // their own; a save from then loads the allocator at zero. Move it
    // past every spacecraft the save holds (idempotent on a current save).
    let highest = state.spacecraft.iter().map(|s| s.id.0).max().unwrap_or(0);
    state.next_spacecraft_id.ensure_past(highest);

    refresh_market_pricing(state);
}

/// A market's name and its destinations' pricing (rate per kilogram,
/// per-launch floor) are the game's current price list, not the world:
/// a saved world takes what a new game on its seed would have — the
/// default archetypes realized for the seed, so the seed's rate
/// multiplier is kept — matched by market id and destination. Volumes,
/// growth, modifiers, activation and everything else stay as saved.
/// Added when "Rideshare / Smallsat" became "Smallsat Launch" with
/// per-launch floors (24_STRATEGIES.md step 5).
fn refresh_market_pricing(state: &mut GameState) {
    let defaults = crate::contract::default_archetypes();
    let current = crate::contract::realize_markets(&state.seed, &defaults);
    for market in &mut state.markets {
        let Some(fresh) = current.iter().map(|r| &r.market).find(|m| m.id == market.id) else { continue };
        market.name = fresh.name.clone();
        market.description = fresh.description.clone();
        let same_places = market.destinations.len() == fresh.destinations.len()
            && market.destinations.iter().zip(&fresh.destinations).all(|(a, b)| a.location_id == b.location_id);
        if same_places {
            // In step, not by location: two orders can end at one place.
            for (dest, f) in market.destinations.iter_mut().zip(&fresh.destinations) {
                dest.rate_per_kg = f.rate_per_kg;
                dest.min_payment = f.min_payment;
            }
        } else {
            // The market's destinations were redrawn (Asteroid Prospecting
            // became a landing instead of a return, then gained samples);
            // live programs keep their own copy, so the market can take the fresh set whole.
            market.destinations = fresh.destinations.clone();
        }
    }
    // Markets the save predates — the EDL programs (25_2_EDL_CORE.md
    // §2.5) — join it as the seed would always have had them: their
    // archetypes into the balance the save carries, their markets into
    // the world, emerging at their trigger year like any other.
    for (arch, realized) in defaults.iter().zip(&current) {
        if state.balance.markets.archetypes.iter().any(|a| a.key == arch.key) {
            continue;
        }
        state.balance.markets.archetypes.push(arch.clone());
        if !state.markets.iter().any(|m| m.id == realized.market.id) {
            let mut market = realized.market.clone();
            if market.active {
                market.activation_date = Some(state.date);
            }
            state.markets.push(market);
        }
    }
}

/// Version-gated shape migrations on the untyped JSON, applied in
/// order. Each arm must be idempotent and must leave the document
/// loadable by the next arm. `from` is the version the file was
/// written at (0 for files that predate versioning).
fn migrate_json(root: &mut serde_json::Value, from: u32) {
    if from < 2 {
        // v1 -> v2: revision queues held vec indices into `flaws` /
        // `improvements`, which shifted under a removal; they now hold
        // ids, and improvements gained one. Improvements are snapshotted
        // onto manufacturing orders and inventory as well as living on
        // projects, so the id stamp walks the whole document; the queue
        // rewrite is project-only.
        stamp_improvement_ids(root);
        if let Some(company) = root.get_mut("player_company") {
            migrate_company_to_v2(company);
        }
        if let Some(comps) = root.get_mut("competitors").and_then(|c| c.as_array_mut()) {
            for comp in comps {
                if let Some(company) = comp.get_mut("company") {
                    migrate_company_to_v2(company);
                }
            }
        }
    }
    if from < 3 {
        migrate_event_log_to_v3(root);
    }
    if from < 4 {
        migrate_engine_scale_to_size_v4(root);
    }
    if from < 7 {
        migrate_discovery_rolls_to_v7(root);
    }
    if from < 9 {
        migrate_solved_deficiencies_to_v9(root);
    }
    if from < 12 {
        migrate_contract_slots_to_v12(root);
    }
    if from < 14 {
        migrate_launch_boosters_to_v14(root);
    }
}

/// v13 -> v14: a launch record's one flyback booster (`booster`,
/// `booster_reserve_kg`) becomes the list `boosters`.
fn migrate_launch_boosters_to_v14(root: &mut serde_json::Value) {
    use serde_json::{json, Value};
    fn migrate_company(company: &mut Value) {
        let records = company.get_mut("launch_history").and_then(Value::as_array_mut).into_iter().flatten();
        for record in records.filter_map(Value::as_object_mut) {
            let outcome = record.remove("booster").unwrap_or(Value::Null);
            let reserve = record.remove("booster_reserve_kg").unwrap_or(Value::Null);
            let boosters = if outcome.is_null() { json!([]) } else {
                json!([{ "label": "booster", "outcome": outcome, "reserve_kg": reserve }])
            };
            record.insert("boosters".into(), boosters);
        }
    }
    if let Some(company) = root.get_mut("player_company") {
        migrate_company(company);
    }
    for comp in root.get_mut("competitors").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(company) = comp.get_mut("company") {
            migrate_company(company);
        }
    }
}

/// v11 -> v12: a contract slot's `aboard: role` becomes `start:
/// Aboard(role)`, in saved scripts and in the copies missions fly, and
/// each mission's slot is on the role it was packed on: nothing could
/// move it before.
fn migrate_contract_slots_to_v12(root: &mut serde_json::Value) {
    use serde_json::{json, Value};
    fn migrate_script(script: &mut Value) -> Vec<Value> {
        let slots = script.get_mut("contracts").and_then(Value::as_array_mut).into_iter().flatten();
        slots.filter_map(Value::as_object_mut).map(|slot| {
            let role = slot.remove("aboard").unwrap_or(json!(0));
            slot.insert("start".into(), json!({ "Aboard": role }));
            role
        }).collect()
    }
    let scripts = root.pointer_mut("/player_company/mission_scripts").and_then(Value::as_array_mut);
    for script in scripts.into_iter().flatten() {
        migrate_script(script);
    }
    for run in root.get_mut("mission_runs").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(on) = run.get_mut("script").map(migrate_script) else { continue };
        let filled = run.get_mut("contracts").and_then(Value::as_array_mut).into_iter().flatten();
        for (slot, role) in filled.zip(on) {
            slot["aboard"] = role;
        }
    }
}

/// v8 -> v9: a technology deficiency's `solved` flag belonged to the
/// world; solving is per company now (22_FLAWS.md §3.6). The flags move
/// into the player's `solved_deficiencies` — only the player ever
/// solved any — and the field is dropped.
fn migrate_solved_deficiencies_to_v9(root: &mut serde_json::Value) {
    use serde_json::{json, Value};
    let mut solved: Vec<Value> = Vec::new();
    if let Some(techs) = root.get_mut("technologies").and_then(Value::as_array_mut) {
        for tech in techs {
            if let Some(defs) = tech.get_mut("deficiencies").and_then(Value::as_array_mut) {
                for def in defs {
                    if let Some(obj) = def.as_object_mut() {
                        let was_solved = obj.remove("solved").and_then(|v| v.as_bool()).unwrap_or(false);
                        if was_solved {
                            if let Some(id) = obj.get("id") {
                                solved.push(id.clone());
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(company) = root.get_mut("player_company").and_then(Value::as_object_mut) {
        company.entry("solved_deficiencies").or_insert(json!(solved));
    }
}

/// v6 -> v7: a flaw stores the uniform draw behind its discoverability
/// (`discovery_roll`) rather than the finished probability, so the
/// exponent can differ per exposure class. Every flaw before v7 was
/// rolled at exponent 2, so the draw is recovered as
/// `sqrt(probability / sqrt(activation))`; a flaw that could never fire
/// keeps a draw of 1. Flaws live on projects, contracted engines,
/// inventory, orders, flights and competitors, so this walks the whole
/// document and recognises a flaw by its `discovery_probability`.
fn migrate_discovery_rolls_to_v7(value: &mut serde_json::Value) {
    use serde_json::{json, Value};
    match value {
        Value::Object(map) => {
            if let (Some(p), Some(act)) = (
                map.get("discovery_probability").and_then(Value::as_f64),
                map.get("activation_chance").and_then(Value::as_f64),
            ) {
                let cap = act.max(0.0).sqrt();
                let roll = if cap > 0.0 { (p / cap).clamp(0.0, 1.0).sqrt() } else { 1.0 };
                map.remove("discovery_probability");
                map.insert("discovery_roll".into(), json!(roll));
            }
            map.values_mut().for_each(migrate_discovery_rolls_to_v7);
        }
        Value::Array(items) => items.iter_mut().for_each(migrate_discovery_rolls_to_v7),
        _ => {}
    }
}

/// v3 -> v4: every engine project, the player's and each competitor's,
/// trades `spec.scale` for `spec.size` = scale × its family's default
/// size, priced with the save's own nozzle balance. A project whose
/// family no longer has a baseline keeps its design's own size. The
/// designs themselves are untouched, so no loaded engine changes.
fn migrate_engine_scale_to_size_v4(root: &mut serde_json::Value) {
    let nozzle: crate::balance_config::NozzleConfig = root.get("balance")
        .and_then(|b| b.get("nozzle"))
        .and_then(|n| serde_json::from_value(n.clone()).ok())
        .unwrap_or_default();
    let migrate_company = |company: &mut serde_json::Value| {
        if let Some(projects) = company.get_mut("engine_projects").and_then(|l| l.as_array_mut()) {
            for project in projects {
                migrate_engine_project_to_v4(project, &nozzle);
            }
        }
    };
    if let Some(company) = root.get_mut("player_company") {
        migrate_company(company);
    }
    if let Some(comps) = root.get_mut("competitors").and_then(|c| c.as_array_mut()) {
        for comp in comps {
            if let Some(company) = comp.get_mut("company") {
                migrate_company(company);
            }
        }
    }
}

fn migrate_engine_project_to_v4(project: &mut serde_json::Value, nozzle: &crate::balance_config::NozzleConfig) {
    // The spec is flattened onto the project (`DesignProject::spec`),
    // so `preset` and `scale` sit beside `design`.
    let Some(obj) = project.as_object_mut() else { return };
    if obj.contains_key("size") {
        return;
    }
    let scale = obj.get("scale").and_then(|s| s.as_f64()).unwrap_or(crate::engine_project::DEFAULT_SCALE);
    let preset = obj.get("preset").cloned()
        .and_then(|p| serde_json::from_value::<crate::engine_project::PropellantPreset>(p).ok());
    let design = obj.get("design").cloned()
        .and_then(|d| serde_json::from_value::<crate::engine::EngineDesign>(d).ok());
    let size = match (&design, preset) {
        (Some(d), Some(p)) => crate::engine_project::default_size(d.cycle, p, nozzle)
            .map(|base| scale * base)
            .unwrap_or_else(|| crate::engine_project::natural_size(d)),
        (Some(d), None) => crate::engine_project::natural_size(d),
        _ => 0.0,
    };
    obj.remove("scale");
    obj.insert("size".into(), serde_json::json!(size));
}

/// The v3 shape of one pre-v3 project event: which kind it was for,
/// which `ProjectEvent` variant it becomes, which field held the
/// design's name, and whether the new variant is a unit (serialised as a
/// bare string rather than `{name: {}}`).
const PROJECT_EVENTS_V3: &[(&str, &str, &str, &str, bool)] = &[
    ("EngineDesignStarted", "Engine", "DesignStarted", "engine_name", true),
    ("EngineDesignComplete", "Engine", "DesignComplete", "engine_name", true),
    ("FlawDiscovered", "Engine", "FlawDiscovered", "engine_name", false),
    ("RevisionComplete", "Engine", "RevisionComplete", "engine_name", true),
    ("ImprovementDiscovered", "Engine", "ImprovementDiscovered", "engine_name", false),
    ("ImprovementActualized", "Engine", "ImprovementActualized", "engine_name", false),
    ("TechDeficienciesFound", "Engine", "TechDeficienciesFound", "engine_name", false),
    ("RocketDesignStarted", "Rocket", "DesignStarted", "rocket_name", true),
    ("RocketDesignComplete", "Rocket", "DesignComplete", "rocket_name", true),
    ("RocketFlawDiscovered", "Rocket", "FlawDiscovered", "rocket_name", false),
    ("RocketRevisionComplete", "Rocket", "RevisionComplete", "rocket_name", true),
    ("RocketDesignModified", "Rocket", "DesignModified", "rocket_name", false),
    ("ReactorDesignStarted", "Reactor", "DesignStarted", "reactor_name", true),
    ("ReactorDesignComplete", "Reactor", "DesignComplete", "reactor_name", true),
    ("ReactorFlawDiscovered", "Reactor", "FlawDiscovered", "reactor_name", false),
    ("ReactorRevisionComplete", "Reactor", "RevisionComplete", "reactor_name", true),
    ("ReactorImprovementDiscovered", "Reactor", "ImprovementDiscovered", "reactor_name", false),
    ("ReactorImprovementActualized", "Reactor", "ImprovementActualized", "reactor_name", false),
    ("ReactorTechDeficienciesFound", "Reactor", "TechDeficienciesFound", "reactor_name", false),
];

/// v2 -> v3: rewrite each pre-v3 project event in the log into
/// `{"Project": {"kind", "name", "event"}}`. Fields the old variant
/// carried beyond the name ride along into the new variant's payload
/// (`flaw_description` becomes `description`); anything else is
/// dropped, as serde would have ignored it anyway.
fn migrate_event_log_to_v3(root: &mut serde_json::Value) {
    use serde_json::{json, Value};
    let Some(entries) = root.get_mut("event_log")
        .and_then(|l| l.get_mut("events"))
        .and_then(|e| e.as_array_mut())
    else {
        return;
    };
    for entry in entries {
        // Each entry is `[date, event]`.
        let Some(event) = entry.get_mut(1) else { continue };
        let Some(obj) = event.as_object() else { continue };
        if obj.len() != 1 {
            continue;
        }
        let old_name = obj.keys().next().cloned().unwrap();
        let Some(&(_, kind, new_variant, name_field, is_unit)) =
            PROJECT_EVENTS_V3.iter().find(|row| row.0 == old_name)
        else {
            continue;
        };
        let mut payload = match event.as_object_mut().unwrap().remove(&old_name) {
            Some(Value::Object(m)) => m,
            _ => continue,
        };
        let name = payload.remove(name_field).unwrap_or(Value::String(String::new()));
        if let Some(d) = payload.remove("flaw_description") {
            payload.insert("description".into(), d);
        }
        let new_event = if is_unit {
            Value::String(new_variant.to_string())
        } else {
            json!({ new_variant: payload })
        };
        *event = json!({ "Project": { "kind": kind, "name": name, "event": new_event } });
    }
}

fn migrate_company_to_v2(company: &mut serde_json::Value) {
    for list in ["engine_projects", "rocket_projects", "reactor_projects"] {
        let Some(projects) = company.get_mut(list).and_then(|l| l.as_array_mut()) else {
            continue;
        };
        for project in projects {
            migrate_project_to_v2(project);
        }
    }
}

/// Give every improvement in the document an `id` equal to its position
/// in its array. Project improvement vecs were append-only, so the
/// position was already a stable identity; snapshots elsewhere (build
/// orders, inventory) are copies and only need the field to exist.
fn stamp_improvement_ids(value: &mut serde_json::Value) {
    use serde_json::{json, Value};
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "improvements" {
                    if let Some(imps) = child.as_array_mut() {
                        for (i, imp) in imps.iter_mut().enumerate() {
                            if let Some(obj) = imp.as_object_mut() {
                                obj.entry("id").or_insert(json!(i));
                            }
                        }
                    }
                } else {
                    stamp_improvement_ids(child);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(stamp_improvement_ids),
        _ => {}
    }
}

/// One project's v1 -> v2 rewrite: set the improvement allocator past
/// the ids `stamp_improvement_ids` assigned, then translate any
/// `Revising` queue from positions to ids.
fn migrate_project_to_v2(project: &mut serde_json::Value) {
    use serde_json::{json, Value};

    let flaw_ids: Vec<Value> = project.get("flaws")
        .and_then(|f| f.as_array())
        .map(|flaws| flaws.iter().map(|f| f.get("id").cloned().unwrap_or(Value::Null)).collect())
        .unwrap_or_default();

    let improvement_count = project.get("improvements")
        .and_then(|i| i.as_array())
        .map_or(0, |i| i.len());
    if let Some(obj) = project.as_object_mut() {
        if obj.contains_key("improvements") {
            obj.entry("next_improvement_id").or_insert(json!(improvement_count));
        }
    }

    let Some(revising) = project.get_mut("status")
        .and_then(|s| s.get_mut("Revising"))
        .and_then(|r| r.as_object_mut())
    else {
        return;
    };
    let positions = |v: Value| -> Vec<usize> {
        v.as_array().into_iter().flatten()
            .filter_map(|i| i.as_u64()).map(|i| i as usize).collect()
    };
    // Rocket projects named the queue `remaining_indices`; engines and
    // reactors `remaining_flaw_indices`.
    for old_key in ["remaining_indices", "remaining_flaw_indices"] {
        if let Some(idx) = revising.remove(old_key) {
            let ids: Vec<Value> = positions(idx).into_iter()
                .filter_map(|i| flaw_ids.get(i).cloned())
                .collect();
            revising.insert("remaining_flaw_ids".into(), Value::Array(ids));
        }
    }
    if let Some(idx) = revising.remove("remaining_improvement_indices") {
        // Ids were just assigned as positions, so this is the identity.
        let ids: Vec<Value> = positions(idx).into_iter().map(|i| json!(i)).collect();
        revising.insert("remaining_improvement_ids".into(), Value::Array(ids));
    }
}

/// Version-gated migrations that need the typed state; shape changes
/// belong in `migrate_json`. `from` is the version the file was written at.
fn migrate(state: &mut GameState, from: u32) {
    if from < 15 {
        // v14 -> v15: designs are weighed again with pack-level batteries;
        // vehicles already built or flying keep the ones they have.
        let companies = std::iter::once(&mut state.player_company)
            .chain(state.competitors.iter_mut().map(|c| &mut c.company));
        for stage in companies.flat_map(|c| &mut c.rocket_projects).flat_map(|p| p.design.stage_groups.iter_mut().flatten()) {
            for source in &mut stage.power_sources {
                if matches!(source.kind, crate::power::PowerSourceKind::Battery) {
                    *source = crate::power::PowerSource::new_battery(source.capacity_kwd);
                }
            }
        }
    }
    if from < 16 {
        // v15 -> v16: a design's top stage runs the avionics, and a panel
        // fitted there grows to cover them. Vehicles already built or
        // flying keep the draw they had.
        let companies = std::iter::once(&mut state.player_company)
            .chain(state.competitors.iter_mut().map(|c| &mut c.company));
        for project in companies.flat_map(|c| &mut c.rocket_projects) {
            crate::stage::fit_avionics(&mut project.design.stage_groups);
            for stage in project.design.stage_groups.iter_mut().flatten() {
                let extra_w = stage.avionics_w;
                let panel = stage.power_sources.iter_mut().find_map(|s| match s.kind {
                    crate::power::PowerSourceKind::SolarPanel { peak_w_at_1au } if extra_w > 0.0 => Some((peak_w_at_1au, s)),
                    _ => None,
                });
                if let Some((had_w, source)) = panel {
                    *source = crate::power::PowerSource::new_solar_panel(had_w + extra_w);
                }
            }
        }
    }
    if from < 13 {
        number_launched_vehicles(state);
    }
    if from < 11 {
        // v10 -> v11: docking takes a port. What is already off the
        // ground could dock when it left, so it keeps that, for nothing;
        // designs and what is in inventory have to be fitted.
        for sc in &mut state.spacecraft {
            give_port(&mut sc.design);
            give_ports_aboard(&mut sc.payloads);
        }
        for flight in &mut state.active_flights {
            give_port(&mut flight.design);
            give_ports_aboard(&mut flight.payloads);
        }
    }
    if from < 10 {
        // v9 -> v10: a project past its design work has drawn its flaws
        // (`DesignProject::flaws_drawn`), so a later rework keeps them.
        let companies = std::iter::once(&mut state.player_company)
            .chain(state.competitors.iter_mut().map(|c| &mut c.company));
        for company in companies {
            let past_design = |s: &crate::project::DesignStatus| !matches!(
                s, crate::project::DesignStatus::Proposed { .. } | crate::project::DesignStatus::InDesign { .. },
            );
            for p in &mut company.engine_projects { p.flaws_drawn = past_design(&p.status); }
            for p in &mut company.rocket_projects { p.flaws_drawn = past_design(&p.status); }
            for p in &mut company.reactor_projects { p.flaws_drawn = past_design(&p.status); }
        }
    }
    if from < 6 {
        for_each_flaw(state, |flaw, is_rocket, groups, seed| {
            let mut rng = seed.world_query(crate::seed::WorldQuery::FlawPhase(flaw.id));
            flaw.assign_legacy_phase(is_rocket, groups, &mut rng);
        });
    }
    if from < 7 {
        // v6 -> v7: every flaw gets its exposure class from its words
        // (22_FLAWS.md step 3); the discovery draw was recovered at the
        // JSON level.
        for_each_flaw(state, |flaw, is_rocket, _, _| flaw.assign_legacy_exposure(is_rocket));
    }
    if from < 8 {
        fill_engine_snapshots_to_v8(state);
    }
    if from < 5 {
        // v4 -> v5: a kerosene or hypergolic expander project becomes a
        // gas generator of the same propellant and vacuum thrust. Built
        // engines keep the designs they were built with.
        let balance = state.balance.clone();
        let companies = std::iter::once(&mut state.player_company)
            .chain(state.competitors.iter_mut().map(|c| &mut c.company));
        for company in companies {
            for project in &mut company.engine_projects {
                project.migrate_removed_family(&balance);
            }
        }
    }
}

/// Number everything off the ground, at any depth. A vehicle's
/// `RocketId` is minted as it launches, so the ids are in launch order.
fn number_launched_vehicles(state: &mut GameState) {
    use crate::flight::Payload;
    type Unit<'a> = (crate::rocket::RocketId, crate::rocket_project::RocketProjectId, &'a mut String);
    fn aboard<'a>(payloads: &'a mut [Payload], units: &mut Vec<Unit<'a>>) {
        for payload in payloads {
            if let Payload::Spacecraft { rocket, rocket_project_id, name, nested_payloads, .. } = payload {
                units.push((rocket.id, *rocket_project_id, name));
                aboard(nested_payloads, units);
            }
        }
    }
    let mut units: Vec<Unit> = Vec::new();
    for sc in &mut state.spacecraft {
        units.push((sc.rocket.id, sc.rocket_project_id, &mut sc.name));
        aboard(&mut sc.payloads, &mut units);
    }
    for flight in &mut state.active_flights {
        units.push((flight.rocket.id, flight.rocket_project_id, &mut flight.rocket_name));
        aboard(&mut flight.payloads, &mut units);
    }
    units.sort_by_key(|(id, _, _)| id.0);
    for (_, project, name) in units {
        if let Some(rp) = state.player_company.rocket_projects.iter_mut().find(|rp| rp.project_id == project) {
            rp.number_unit(name);
        }
    }
}

fn give_port(design: &mut crate::rocket::RocketDesign) {
    if let Some(top) = design.stage_groups.last_mut().and_then(|g| g.first_mut()) {
        top.docking_port.get_or_insert(crate::stage::DockingPort { mass_kg: 0.0 });
    }
}

fn give_ports_aboard(payloads: &mut [crate::flight::Payload]) {
    for payload in payloads {
        if let crate::flight::Payload::Spacecraft { design, nested_payloads, .. } = payload {
            give_port(design);
            give_ports_aboard(nested_payloads);
        }
    }
}

/// Visit every flaw in a save — on projects, contracted engines,
/// inventory rockets, pending integration orders and flights, for the
/// player and each competitor — with whether it is a rocket's and how
/// many stage groups that rocket has. v5 -> v6 assigned phases and
/// stages this way (phase from the description's pool entry, group from
/// the world seed keyed by flaw id, so the same save migrates the same
/// way every time); v6 -> v7 assigned exposures.
fn for_each_flaw(
    state: &mut GameState,
    mut visit: impl FnMut(&mut crate::flaw::Flaw, bool, usize, &crate::seed::GameSeed),
) {
    let seed = &state.seed;
    let companies = std::iter::once(&mut state.player_company)
        .chain(state.competitors.iter_mut().map(|c| &mut c.company));
    for company in companies {
        let groups_of = |company: &crate::company::Company, pid: crate::rocket_project::RocketProjectId| {
            company.rocket_projects.iter()
                .find(|rp| rp.project_id == pid)
                .map_or(1, |rp| rp.design.stage_groups.len())
        };
        for p in &mut company.engine_projects {
            for f in &mut p.flaws { visit(f, false, 0, seed); }
        }
        for p in &mut company.reactor_projects {
            for f in &mut p.flaws { visit(f, false, 0, seed); }
        }
        for ce in &mut company.contracted_engines {
            for f in &mut ce.flaws { visit(f, false, 0, seed); }
        }
        for p in &mut company.rocket_projects {
            let groups = p.design.stage_groups.len();
            for f in &mut p.flaws { visit(f, true, groups, seed); }
        }
        let rocket_groups: Vec<usize> = company.manufacturing.inventory.rockets.iter()
            .map(|r| groups_of(company, r.rocket_project_id))
            .collect();
        for (r, groups) in company.manufacturing.inventory.rockets.iter_mut().zip(rocket_groups) {
            for f in &mut r.rocket_flaws { visit(f, true, groups, seed); }
        }
        for e in &mut company.manufacturing.inventory.engines {
            for f in &mut e.flaws { visit(f, false, 0, seed); }
        }
        let order_groups: Vec<Option<usize>> = company.manufacturing.orders.iter()
            .map(|o| match &o.order_type {
                crate::manufacturing::ManufacturingOrderType::RocketIntegration { rocket_project_id, .. } =>
                    Some(groups_of(company, *rocket_project_id)),
                _ => None,
            })
            .collect();
        for (o, groups) in company.manufacturing.orders.iter_mut().zip(order_groups) {
            match (&mut o.order_type, groups) {
                (crate::manufacturing::ManufacturingOrderType::RocketIntegration { rocket_flaws, .. }, Some(groups)) => {
                    for f in rocket_flaws.iter_mut() { visit(f, true, groups, seed); }
                }
                (crate::manufacturing::ManufacturingOrderType::Engine { flaws, .. }, _) => {
                    for f in flaws.iter_mut() { visit(f, false, 0, seed); }
                }
                _ => {}
            }
        }
    }
    for flight in &mut state.active_flights {
        let groups = flight.design.stage_groups.len();
        for f in &mut flight.rocket_flaws { visit(f, true, groups, seed); }
    }
}

/// v7 -> v8: built units carry their engines' flaws (22_FLAWS.md step
/// 8). Everything built before — stages on the shelf, integrated
/// rockets, pending integration orders, flights, parked spacecraft and
/// nested spacecraft payloads — takes a snapshot of its engines'
/// projects as they are now, which is what it would have carried had
/// it been built today; a parked spacecraft without rocket flaws takes
/// its project's. Nothing already carrying snapshots is touched.
fn fill_engine_snapshots_to_v8(state: &mut GameState) {
    use crate::flight::Payload;
    use crate::launch::engine_snapshots_for;
    use crate::manufacturing::{ManufacturingOrderType, StageEngineFlaws};

    fn fill_payloads(
        payloads: &mut [Payload],
        engines: &[crate::engine_project::EngineProject],
        contracted: &[crate::third_party::ContractedEngine],
    ) {
        for p in payloads.iter_mut() {
            if let Payload::Spacecraft { design, nested_payloads, stage_engine_flaws, .. } = p {
                if stage_engine_flaws.is_empty() {
                    *stage_engine_flaws = engine_snapshots_for(design, engines, contracted);
                }
                fill_payloads(nested_payloads, engines, contracted);
            }
        }
    }

    let companies = std::iter::once(&mut state.player_company)
        .chain(state.competitors.iter_mut().map(|c| &mut c.company));
    for company in companies {
        let engines = company.engine_projects.clone();
        let contracted = company.contracted_engines.clone();
        let design_of = |pid: crate::rocket_project::RocketProjectId| {
            company.rocket_projects.iter().find(|rp| rp.project_id == pid).map(|rp| rp.design.clone())
        };
        let stage_snapshots: Vec<Option<StageEngineFlaws>> = company.manufacturing.inventory.stages.iter()
            .map(|stg| design_of(stg.rocket_project_id).and_then(|design| {
                engine_snapshots_for(&design, &engines, &contracted).into_iter()
                    .find(|s| s.group_index == stg.group_index && s.stage_index == stg.stage_index)
            }))
            .collect();
        for (stg, snap) in company.manufacturing.inventory.stages.iter_mut().zip(stage_snapshots) {
            if stg.engine_snapshot.is_none() {
                stg.engine_snapshot = snap;
            }
        }
        let rocket_snapshots: Vec<Vec<StageEngineFlaws>> = company.manufacturing.inventory.rockets.iter()
            .map(|r| design_of(r.rocket_project_id).map_or_else(Vec::new, |d| engine_snapshots_for(&d, &engines, &contracted)))
            .collect();
        for (r, snaps) in company.manufacturing.inventory.rockets.iter_mut().zip(rocket_snapshots) {
            if r.stage_engine_flaws.is_empty() {
                r.stage_engine_flaws = snaps;
            }
        }
        let order_snapshots: Vec<Vec<StageEngineFlaws>> = company.manufacturing.orders.iter()
            .map(|o| match &o.order_type {
                ManufacturingOrderType::RocketIntegration { rocket_project_id, .. } =>
                    design_of(*rocket_project_id).map_or_else(Vec::new, |d| engine_snapshots_for(&d, &engines, &contracted)),
                _ => Vec::new(),
            })
            .collect();
        for (o, snaps) in company.manufacturing.orders.iter_mut().zip(order_snapshots) {
            if let ManufacturingOrderType::RocketIntegration { stage_engine_flaws, .. } = &mut o.order_type {
                if stage_engine_flaws.is_empty() {
                    *stage_engine_flaws = snaps;
                }
            }
        }
    }
    let engines = state.player_company.engine_projects.clone();
    let contracted = state.player_company.contracted_engines.clone();
    for flight in &mut state.active_flights {
        if flight.stage_engine_flaws.is_empty() {
            flight.stage_engine_flaws = engine_snapshots_for(&flight.design, &engines, &contracted);
        }
        fill_payloads(&mut flight.payloads, &engines, &contracted);
    }
    let project_flaws: Vec<(crate::rocket_project::RocketProjectId, Vec<crate::flaw::Flaw>)> =
        state.player_company.rocket_projects.iter().map(|rp| (rp.project_id, rp.flaws.clone())).collect();
    for sc in &mut state.spacecraft {
        if sc.stage_engine_flaws.is_empty() {
            sc.stage_engine_flaws = engine_snapshots_for(&sc.design, &engines, &contracted);
        }
        if sc.rocket_flaws.is_empty() {
            if let Some((_, flaws)) = project_flaws.iter().find(|(pid, _)| *pid == sc.rocket_project_id) {
                sc.rocket_flaws = flaws.clone();
            }
        }
        fill_payloads(&mut sc.payloads, &engines, &contracted);
    }
}

/// A save from before a technology existed gets it on load, generated
/// from the world seed as a new game would (23_DEFICIENCIES.md §4
/// added staged combustion and full-flow). Technologies the save has
/// keep their state.
fn ensure_technologies(state: &mut GameState) {
    let generated = crate::technology::generate_technologies(&state.seed, &state.balance.technology);
    for tech in generated {
        if !state.technologies.iter().any(|t| t.id == tech.id) {
            state.technologies.push(tech);
        }
    }
}

/// How many rotating autosave slots each company keeps.
pub const AUTOSAVE_SLOTS: u32 = 3;

/// Path for autosave slot `n` (1-based) of a company, inside `dir`.
pub fn autosave_slot_path_in(dir: &Path, company_name: &str, slot: u32) -> PathBuf {
    dir.join(format!("{}.auto{}.json", sanitize_name(company_name), slot))
}

/// Path for autosave slot `n` (1-based) in the default save directory.
pub fn autosave_slot_path(company_name: &str, slot: u32) -> PathBuf {
    autosave_slot_path_in(&save_dir(), company_name, slot)
}

/// The slot to write next: the first one that doesn't exist yet,
/// otherwise the oldest. Derived from the filesystem rather than
/// tracked in the save, so rotation survives restarts and crashes
/// without a counter to keep in sync.
pub fn next_autosave_slot_in(dir: &Path, company_name: &str) -> u32 {
    let mut oldest = (1, None::<std::time::SystemTime>);
    for slot in 1..=AUTOSAVE_SLOTS {
        let path = autosave_slot_path_in(dir, company_name, slot);
        let mtime = fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        match mtime {
            // An empty slot always wins — fill all three before reusing.
            None => return slot,
            Some(t) => {
                if oldest.1.is_none_or(|best| t < best) {
                    oldest = (slot, Some(t));
                }
            }
        }
    }
    oldest.0
}

/// The slot to write next in the default save directory.
pub fn next_autosave_slot(company_name: &str) -> u32 {
    next_autosave_slot_in(&save_dir(), company_name)
}

/// Write a rotating autosave into `dir`. Returns the path written.
pub fn autosave_in(dir: &Path, state: &GameState) -> io::Result<PathBuf> {
    let name = &state.player_company.name;
    let path = autosave_slot_path_in(dir, name, next_autosave_slot_in(dir, name));
    save_game(state, &path)?;
    Ok(path)
}

/// Write a rotating autosave to the default save directory.
pub fn autosave(state: &GameState) -> io::Result<PathBuf> {
    autosave_in(&save_dir(), state)
}

/// Where a crash dump puts the state it rescued. Kept out of the
/// autosave rotation so a later autosave can't overwrite the one save
/// that captures the bug.
pub fn emergency_save_path(company_name: &str) -> PathBuf {
    save_dir().join(format!("{}.crash.json", sanitize_name(company_name)))
}

/// Filesystem-safe form of a company name.
fn sanitize_name(company_name: &str) -> String {
    company_name.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

/// Root data directory — saves, autosaves, and reports all live under
/// here, and this is the only function that decides where "here" is.
///
/// - Windows: `%APPDATA%\RocketTycoon` (no leading dot — a dotdir is a
///   Unix convention and just looks like a broken folder in Explorer).
/// - Everywhere else: `$HOME/.rocket_tycoon`, unchanged from M1, so
///   nobody's existing saves move. There is no migration to write:
///   the Unix path never changed and Windows has no prior installs to
///   migrate from.
///
/// `ROCKET_TYCOON_DATA_DIR` overrides both. That exists for players who
/// keep their home directory tidy, and it means the game can be pointed
/// at a scratch directory without touching `HOME` — which broke `cargo`
/// itself the first time the tests tried it, since rustup lives there.
pub fn data_dir() -> PathBuf {
    resolve_data_dir(
        std::env::var_os("ROCKET_TYCOON_DATA_DIR").as_deref(),
        std::env::var_os("APPDATA").as_deref(),
        std::env::var_os("HOME").as_deref(),
        cfg!(windows),
    )
}

/// The path choice as a pure function of the environment, so the
/// Windows rule is testable from Linux and vice versa. `cfg!(windows)`
/// is passed in rather than read here for exactly that reason: a
/// `#[cfg]`-gated body would only ever be checked by the platform it
/// was written for, and CI would find the mistake instead of the tests.
fn resolve_data_dir(
    over: Option<&std::ffi::OsStr>,
    appdata: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
    windows: bool,
) -> PathBuf {
    // An override set to the empty string is a misconfiguration, not a
    // request to write into the filesystem root.
    if let Some(dir) = over.filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let (base, name) = if windows {
        (appdata, "RocketTycoon")
    } else {
        (home, ".rocket_tycoon")
    };
    match base.filter(|b| !b.is_empty()) {
        Some(base) => Path::new(base).join(name),
        // Both vars are set by every normal login on their platform.
        // Falling back to the working directory keeps a save possible
        // in a stripped environment (a bare `cron`, a Docker `RUN`)
        // rather than losing the player's game to a panic.
        None => PathBuf::from(".").join(name),
    }
}

/// Default save directory.
pub fn save_dir() -> PathBuf {
    data_dir().join("saves")
}

/// Build a save file path for a company name.
pub fn save_path(company_name: &str) -> std::path::PathBuf {
    save_dir().join(format!("{}.json", sanitize_name(company_name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_path() -> std::path::PathBuf {
        // Unique per call so save tests running in parallel never share a
        // file (they'd otherwise read each other's data intermittently).
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join("rocket_tycoon_test");
        fs::create_dir_all(&dir).unwrap();
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        dir.join(format!("test_save_{}_{}.json", std::process::id(), n))
    }

    #[test]
    fn test_save_and_load_roundtrip() {
        let path = temp_path();
        let mut state = GameState::new("TestCorp".into(), 42);

        // Advance a few days to have some state
        for _ in 0..5 {
            state.advance_day();
        }

        save_game(&state, &path).expect("save failed");
        let loaded = load_game(&path).expect("load failed");

        assert_eq!(loaded.date, state.date);
        assert_eq!(loaded.start_date, state.start_date);
        assert_eq!(loaded.player_company.name, "TestCorp");
        // Starting money minus initial team hiring cost
        assert!((loaded.player_company.money - state.player_company.money).abs() < 0.01);
        assert_eq!(loaded.seed.seed(), 42);
        assert_eq!(loaded.event_log.len(), state.event_log.len());

        // Clean up
        let _ = fs::remove_file(&path);
    }

    /// A v1 save with an engine project mid-revision: the flaw queue
    /// held positions, improvements had no ids, and the project had no
    /// allocator. After load the queue names the same flaws by id and
    /// the improvements are numbered by position.
    #[test]
    fn v1_revision_queues_migrate_to_ids() {
        use crate::engine::EngineCycle;
        use crate::engine_project::{EngineDesignStatus, PropellantPreset};
        use crate::flaw::{Flaw, FlawConsequence, FlawId, FlawTrigger};
        use crate::project::ImprovementId;
        use serde_json::{json, Value};

        let mut state = GameState::new("Mig Co".into(), 42);
        let balance = state.balance.clone();
        state.player_company.start_engine_project(
            "Old".into(), EngineCycle::GasGenerator, PropellantPreset::Kerolox, 1.0, None, &balance,
        );
        {
            let ep = &mut state.player_company.engine_projects[0];
            for (id, discovered) in [(10u64, false), (11, true), (12, true)] {
                ep.flaws.push(Flaw {
                    id: FlawId(id),
                    description: format!("flaw {id}"),
                    consequence: FlawConsequence::EngineLoss,
                    activation_chance: 0.1,
                    discovery_roll: 0.5,
                    discovered,
                    trigger: FlawTrigger::PerFlight,
                    phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
                });
            }
            for (i, actualized) in [(0u64, true), (1, false)] {
                ep.improvements.push(crate::engine_project::EngineImprovement {
                    id: ImprovementId(i),
                    description: format!("imp {i}"),
                    kind: crate::engine_project::EngineImprovementKind::Isp(0.02),
                    actualized,
                    accepted: true,
                });
            }
            ep.next_improvement_id = crate::id::IdAllocator::starting_at(2);
            ep.status = EngineDesignStatus::Revising {
                remaining_flaw_ids: vec![FlawId(11), FlawId(12)],
                remaining_improvement_ids: vec![ImprovementId(1)],
                remaining_tech_deficiency_ids: Vec::new(),
                work_completed: 3.0,
            };
        }

        // Downgrade the document to the v1 shape by hand.
        let mut raw = serde_json::to_value(&state).unwrap();
        raw.as_object_mut().unwrap().insert("save_version".into(), json!(1));
        let ep = &mut raw["player_company"]["engine_projects"][0];
        ep.as_object_mut().unwrap().remove("next_improvement_id");
        for imp in ep["improvements"].as_array_mut().unwrap() {
            imp.as_object_mut().unwrap().remove("id");
        }
        let rev = ep["status"]["Revising"].as_object_mut().unwrap();
        rev.remove("remaining_flaw_ids");
        rev.remove("remaining_improvement_ids");
        rev.insert("remaining_flaw_indices".into(), json!([1, 2]));
        rev.insert("remaining_improvement_indices".into(), json!([1]));
        assert!(ep["improvements"][0].get("id").is_none(), "premise: v1 has no ids");

        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("v1 save should load");
        let _ = fs::remove_file(&path);

        assert_eq!(loaded.save_version, SAVE_VERSION);
        let ep = &loaded.player_company.engine_projects[0];
        assert_eq!(ep.next_improvement_id.next_raw(), 2);
        assert_eq!(ep.improvements[0].id, ImprovementId(0));
        assert_eq!(ep.improvements[1].id, ImprovementId(1));
        match &ep.status {
            EngineDesignStatus::Revising { remaining_flaw_ids, remaining_improvement_ids, work_completed, .. } => {
                assert_eq!(remaining_flaw_ids, &vec![FlawId(11), FlawId(12)]);
                assert_eq!(remaining_improvement_ids, &vec![ImprovementId(1)]);
                assert_eq!(*work_completed, 3.0);
            }
            other => panic!("expected Revising, got {other:?}"),
        }
        let _: Value = serde_json::to_value(&loaded).unwrap(); // re-serialisable
    }

    /// The rocket variant named its queue differently. Taken from the
    /// real m4 corpus save with one project's flaws and status
    /// rewritten (the bot had revised every flaw away, so two are put
    /// back), so the rest of the document is genuine v0 output.
    /// v3 -> v4: an engine project's scale becomes its size — the
    /// family default times the scale — and its design is untouched.
    #[test]
    fn v3_engine_scale_becomes_size() {
        use crate::engine::EngineCycle;
        use crate::engine_project::{default_size, PropellantPreset};
        let mut state = GameState::with_money("V3".into(), 1_000_000_000.0, 1);
        state.player_company.start_engine_project(
            "Twice".into(), EngineCycle::GasGenerator, PropellantPreset::Kerolox, 2.0, None, &state.balance,
        );
        let thrust = state.player_company.engine_projects[0].design.thrust_n;
        let mut raw = serde_json::to_value(&state).unwrap();
        let ep = raw["player_company"]["engine_projects"][0].as_object_mut().unwrap();
        ep.remove("size");
        ep.insert("scale".into(), serde_json::json!(2.0));
        raw["save_version"] = serde_json::json!(3);

        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("v3 save should load");
        let _ = fs::remove_file(&path);

        let ep = &loaded.player_company.engine_projects[0];
        let base = default_size(EngineCycle::GasGenerator, PropellantPreset::Kerolox, &loaded.balance.nozzle).unwrap();
        assert!((ep.spec.size - 2.0 * base).abs() < 1e-12, "size = scale × the family default");
        assert!((ep.scale(&loaded.balance.nozzle) - 2.0).abs() < 1e-12);
        assert_eq!(ep.design.thrust_n, thrust, "the design is not re-derived on load");
    }

    /// v4 -> v5: a kerosene expander (a family that no longer exists)
    /// loads as a kerosene gas generator with the same vacuum thrust,
    /// keeping its flaws and its actualized Isp improvement.
    #[test]
    fn v4_kerosene_expander_becomes_a_gas_generator() {
        use crate::engine::EngineCycle;
        use crate::engine_project::{EngineImprovementKind, PropellantPreset};
        use crate::project::{Improvement, ImprovementId};
        let mut state = GameState::with_money("V4".into(), 1_000_000_000.0, 1);
        state.player_company.start_engine_project(
            "Coker".into(), EngineCycle::GasGenerator, PropellantPreset::Kerolox, 0.2, None, &state.balance,
        );
        let vac_thrust = 150_000.0;
        {
            let ep = &mut state.player_company.engine_projects[0];
            ep.design = ep.design.with_vacuum_bell(&state.balance.nozzle);
            ep.design.cycle = EngineCycle::Expander;
            ep.design.thrust_n = vac_thrust;
            ep.complexity = 7;
            ep.improvements.push(Improvement {
                id: ImprovementId(0), description: "injector".into(),
                kind: EngineImprovementKind::Isp(0.02), actualized: true, accepted: true,
            });
        }
        let flaws = state.player_company.engine_projects[0].flaws.len();
        let mut raw = serde_json::to_value(&state).unwrap();
        raw["save_version"] = serde_json::json!(4);

        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("v4 save should load");
        let _ = fs::remove_file(&path);

        let ep = &loaded.player_company.engine_projects[0];
        assert_eq!(ep.design.cycle, EngineCycle::GasGenerator);
        assert_eq!(ep.spec.preset, PropellantPreset::Kerolox);
        assert_eq!(ep.complexity, 6);
        assert_eq!(ep.flaws.len(), flaws);
        assert!(!ep.design.is_vacuum_variant(), "the project holds the sea-level form");
        let vac = ep.design_variant(true, &loaded.balance.nozzle);
        assert!((vac.thrust_n / vac_thrust - 1.0).abs() < 0.01, "vacuum thrust kept: {}", vac.thrust_n);
        let plain = crate::engine_project::engine_baseline(EngineCycle::GasGenerator, PropellantPreset::Kerolox)
            .unwrap()
            .design(ep.design.id, String::new(), EngineCycle::GasGenerator, PropellantPreset::Kerolox,
                ep.scale(&loaded.balance.nozzle), false, &loaded.balance.nozzle);
        assert!((ep.design.isp_s / plain.isp_s - 1.02).abs() < 1e-9, "Isp improvement re-applied");
    }

    #[test]
    fn v0_rocket_revision_queue_migrates_to_ids() {
        use crate::rocket_project::RocketDesignStatus;
        use serde_json::json;

        let corpus = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/saves/m4.json");
        let mut raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(corpus).unwrap()).unwrap();
        let rp = &mut raw["player_company"]["rocket_projects"][0];
        let flaw = |id: u64| json!({
            "id": id, "description": format!("flaw {id}"), "consequence": "EngineLoss",
            "activation_chance": 0.1, "discovery_probability": 0.5, "discovered": true,
            "trigger": "PerFlight",
        });
        let flaw_ids = [501u64, 502];
        rp["flaws"] = json!([flaw(flaw_ids[0]), flaw(flaw_ids[1])]);
        rp["status"] = json!({ "Revising": { "remaining_indices": [1, 0], "work_completed": 0.0 } });

        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("v0 save should load");
        let _ = fs::remove_file(&path);

        match &loaded.player_company.rocket_projects[0].status {
            RocketDesignStatus::Revising { remaining_flaw_ids, .. } => {
                let got: Vec<u64> = remaining_flaw_ids.iter().map(|f| f.0).collect();
                assert_eq!(got, vec![flaw_ids[1], flaw_ids[0]], "positions map to the flaws they pointed at, in order");
            }
            other => panic!("expected Revising, got {other:?}"),
        }
    }

    /// Pre-v3 event logs carried one variant per (kind, happening);
    /// they load as `Project` events and read the same. A stray field
    /// an even older writer added (`flaw_count`, dropped in M5) is
    /// still ignored.
    #[test]
    fn v2_event_log_migrates_to_project_events() {
        use serde_json::json;

        let state = GameState::new("Log Co".into(), 42);
        let mut raw = serde_json::to_value(&state).unwrap();
        raw.as_object_mut().unwrap().insert("save_version".into(), json!(2));
        let date = json!({ "year": 2001, "month": 3, "day": 4 });
        raw["event_log"]["events"] = json!([
            [date, "GameStarted"],
            [date, { "RocketDesignComplete": { "rocket_name": "Smol", "flaw_count": 5 } }],
            [date, { "FlawDiscovered": { "engine_name": "BLV", "flaw_description": "Turbopump seal leak" } }],
            [date, { "ReactorImprovementDiscovered": { "reactor_name": "Mk1", "description": "x: +2% power" } }],
            [date, { "RocketDesignModified": { "rocket_name": "Smol", "new_flaw": true } }],
        ]);

        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("v2 save should load");
        let _ = fs::remove_file(&path);

        let texts: Vec<String> = loaded.event_log.iter().map(|(_, e)| e.to_string()).collect();
        assert_eq!(texts, vec![
            "Company founded".to_string(),
            "Rocket design complete: Smol".into(),
            "Engine flaw in BLV: Turbopump seal leak".into(),
            "Improvement found for Mk1: x: +2% power".into(),
            "Modified Smol — introduced a new design flaw".into(),
        ]);
        assert_eq!(loaded.save_version, SAVE_VERSION);
    }

    #[test]
    fn test_save_path_sanitization() {
        let path = save_path("My Cool Company!");
        assert!(path.to_string_lossy().contains("My_Cool_Company_"));
    }

    /// `resolve_data_dir` is pure, so both platforms' rules are checked
    /// on every platform. Reads nothing from the real environment.
    mod data_dir {
        use super::super::resolve_data_dir;
        use std::ffi::OsStr;
        use std::path::PathBuf;

        fn os(s: &str) -> &OsStr {
            OsStr::new(s)
        }

        fn resolve(over: Option<&str>, appdata: &str, home: &str, windows: bool) -> PathBuf {
            resolve_data_dir(
                over.map(os), Some(os(appdata)), Some(os(home)), windows,
            )
        }

        #[test]
        fn each_platform_uses_its_own_convention() {
            assert_eq!(
                resolve(None, r"C:\Users\a\AppData\Roaming", r"C:\Users\a", true),
                PathBuf::from(r"C:\Users\a\AppData\Roaming").join("RocketTycoon"),
                "Windows should use %APPDATA%, with no leading dot",
            );
            assert_eq!(
                resolve(None, "", "/home/a", false),
                PathBuf::from("/home/a/.rocket_tycoon"),
                "Unix must keep the M1 path — existing saves live there",
            );
        }

        #[test]
        fn the_override_wins_on_both_platforms() {
            for windows in [true, false] {
                assert_eq!(
                    resolve(Some("/scratch/rt"), r"C:\AppData", "/home/a", windows),
                    PathBuf::from("/scratch/rt"),
                );
            }
        }

        #[test]
        fn an_empty_variable_is_ignored_rather_than_used_as_a_root() {
            // `VAR=` is a misconfiguration; joining onto it would put
            // saves in the filesystem root.
            assert_eq!(
                resolve(Some(""), "", "/home/a", false),
                PathBuf::from("/home/a/.rocket_tycoon"),
            );
            assert_eq!(
                resolve(None, "", "", true),
                PathBuf::from("./RocketTycoon"),
            );
        }

        #[test]
        fn a_missing_home_falls_back_to_the_working_directory() {
            // Saving somewhere odd beats panicking and losing the game.
            assert_eq!(
                resolve_data_dir(None, None, None, false),
                PathBuf::from("./.rocket_tycoon"),
            );
            assert_eq!(
                resolve_data_dir(None, None, None, true),
                PathBuf::from("./RocketTycoon"),
            );
        }
    }

    #[test]
    fn test_save_and_load_with_spacecraft_payload() {
        // Round-trip a Spacecraft (carrying a nested Spacecraft payload)
        // through save/load and confirm the nested manifest survives.
        use crate::engine::{EngineCycle, EngineDesign, Propulsion, EngineId, PropellantFraction};
        use crate::flight::Payload;
        use crate::game_state::Spacecraft;
        use crate::propellant::Propellant;
        use crate::rocket::{RocketDesign, RocketDesignId, RocketId};
        use crate::rocket_project::RocketProjectId;
        use crate::stage::{Stage, StageId};

        let path = temp_path();
        let mut state = GameState::with_money("PayloadCorp".into(), 100.0, 7);

        let make_design = |id: u64, name: &str| -> RocketDesign {
            let engine = EngineDesign {
                id: EngineId(id), name: "E".into(),
                cycle: EngineCycle::GasGenerator,
                thrust_n: 1.0, mass_kg: 1.0, isp_s: 100.0,

                propellant_mix: vec![PropellantFraction {
                    propellant: Propellant::LOX, mass_fraction: 1.0,
                }],
                propulsion: Propulsion::nozzle(9_000_000.0, 1998.37, 1.2, false),
            };
            let stage = Stage {
                id: StageId(id), name: "S".into(),
                engine, engine_count: 1,
                propellant_mass_kg: 100.0, structural_mass_kg: 10.0,
                fairing: None,
                material: crate::structure::StructuralMaterial::Aluminium,
                power_sources: Vec::new(),
                landing: None, heat_shield: None, legs: None, recovery: None,
                docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
            };
            RocketDesign {
                id: RocketDesignId(id), name: name.into(),
                stage_groups: vec![vec![stage]],
            }
        };
        let csm_design = make_design(1, "CSM");
        let lem_design = make_design(2, "LEM");
        let lem_rocket = lem_design.instantiate(RocketId(2), 0.0);
        let csm_rocket = csm_design.instantiate(RocketId(1), 0.0);

        let lem_payload = Payload::Spacecraft {
            deploy_at: Some("lunar_surface".into()),
            design: lem_design,
            rocket: lem_rocket,
            nested_payloads: vec![],
            rocket_project_id: RocketProjectId(2),
            name: "LEM".into(), rocket_flaws: Vec::new(), stage_engine_flaws: Vec::new(),
        };
        state.spacecraft.push(Spacecraft {
            id: crate::game_state::SpacecraftId(1),
            name: "CSM".into(),
            rocket: csm_rocket,
            design: csm_design,
            location: crate::location::LocationId::of("lunar_orbit"),
            rocket_project_id: RocketProjectId(1),
            payloads: vec![lem_payload],
            rocket_flaws: Vec::new(),
            stage_engine_flaws: Vec::new(),
        });

        save_game(&state, &path).expect("save failed");
        let loaded = load_game(&path).expect("load failed");

        assert_eq!(loaded.spacecraft.len(), 1);
        assert_eq!(loaded.spacecraft[0].payloads.len(), 1);
        match &loaded.spacecraft[0].payloads[0] {
            Payload::Spacecraft { name, deploy_at, .. } => {
                assert_eq!(name, "LEM");
                assert_eq!(deploy_at.as_deref(), Some("lunar_surface"));
            }
            _ => panic!("nested payload variant lost in round-trip"),
        }

        // v10 -> v11: a save from before docking ports gives one, for
        // nothing, to everything in space at any depth, and none to a
        // design on the drawing board.
        assert!(!loaded.spacecraft[0].design.has_docking_port(), "a save of today is left as it is");
        let mut grounded = make_design(3, "Grounded");
        grounded.stage_groups[0][0].docking_port = None;
        state.player_company.rocket_projects.push(crate::rocket_project::RocketProject::new(
            RocketProjectId(3), grounded, &state.balance,
        ));
        let mut raw = serde_json::to_value(&state).unwrap();
        raw["save_version"] = serde_json::json!(10);
        fs::write(&path, raw.to_string()).unwrap();
        let old = load_game(&path).expect("load failed");
        assert_eq!(old.save_version, SAVE_VERSION);
        let ported = |d: &RocketDesign| d.stage_groups[0][0].docking_port == Some(crate::stage::DockingPort { mass_kg: 0.0 });
        let ship = &old.spacecraft[0];
        assert!(ported(&ship.design));
        assert!(matches!(&ship.payloads[0], Payload::Spacecraft { design, .. } if ported(design)));
        assert_eq!(ship.design.total_mass_kg(), state.spacecraft[0].design.total_mass_kg());
        assert!(!old.player_company.rocket_projects[0].design.has_docking_port());

        // v14 -> v15: a battery on a design weighs what a pack does; one
        // already in space is the one that was built.
        let mut heavier: GameState = serde_json::from_value(serde_json::to_value(&state).unwrap()).unwrap();
        let bare_cells = crate::power::PowerSource { mass_kg: 48.0, ..crate::power::PowerSource::new_battery(0.5) };
        heavier.player_company.rocket_projects[0].design.stage_groups[0][0].power_sources = vec![bare_cells.clone()];
        heavier.spacecraft[0].design.stage_groups[0][0].power_sources = vec![bare_cells];
        let mut raw = serde_json::to_value(&heavier).unwrap();
        raw["save_version"] = serde_json::json!(14);
        fs::write(&path, raw.to_string()).unwrap();
        let old = load_game(&path).expect("load failed");
        let battery_kg = |d: &RocketDesign| d.stage_groups[0][0].power_sources[0].mass_kg;
        assert_eq!(battery_kg(&old.player_company.rocket_projects[0].design), crate::power::PowerSource::new_battery(0.5).mass_kg);
        assert_eq!(battery_kg(&old.spacecraft[0].design), 48.0);

        // v15 -> v16: a design's top stage runs the avionics off a panel
        // grown to match; one already in space draws what it did.
        let mut dim: GameState = serde_json::from_value(serde_json::to_value(&state).unwrap()).unwrap();
        for design in [&mut dim.player_company.rocket_projects[0].design, &mut dim.spacecraft[0].design] {
            let stage = &mut design.stage_groups[0][0];
            stage.power_sources = vec![crate::power::solar_panel_for_stage_demand(stage)];
        }
        let mut raw = serde_json::to_value(&dim).unwrap();
        raw["save_version"] = serde_json::json!(15);
        fs::write(&path, raw.to_string()).unwrap();
        let old = load_game(&path).expect("load failed");
        let top = &old.player_company.rocket_projects[0].design.stage_groups[0][0];
        assert_eq!(top.avionics_w, crate::power::AVIONICS_W);
        assert!((top.supply_w(1.0) - top.housekeeping_w()).abs() < 1e-6);
        assert_eq!(old.spacecraft[0].design.stage_groups[0][0].avionics_w, 0.0);
        assert_eq!(old.spacecraft[0].design.total_mass_kg(), dim.spacecraft[0].design.total_mass_kg());

        // v12 -> v13: what is out there is numbered by when it left, the
        // next launch goes on from there, and a save of today is left be.
        let project = state.player_company.rocket_projects[0].project_id;
        let first = &mut state.spacecraft[0];
        first.rocket.id = RocketId(9);
        first.rocket_project_id = project;
        first.name = "Mule".into();
        let Payload::Spacecraft { rocket, rocket_project_id, name, .. } = &mut first.payloads[0] else { unreachable!() };
        (rocket.id, *rocket_project_id, *name) = (RocketId(8), project, "Mule".into());
        let mut earliest = first.clone();
        earliest.payloads.clear();
        earliest.rocket.id = RocketId(2);
        state.spacecraft.push(earliest);
        let mut raw = serde_json::to_value(&state).unwrap();
        raw["save_version"] = serde_json::json!(12);
        fs::write(&path, raw.to_string()).unwrap();
        for _ in 0..2 {
            let old = load_game(&path).expect("load failed");
            assert_eq!((old.spacecraft[0].name.as_str(), old.spacecraft[1].name.as_str()), ("Mule 3", "Mule 1"));
            assert!(matches!(&old.spacecraft[0].payloads[0], Payload::Spacecraft { name, .. } if name == "Mule 2"));
            assert_eq!(old.player_company.rocket_projects[0].flights, 3);
            save_game(&old, &path).unwrap();
        }

        let _ = fs::remove_file(&path);
    }

    /// v5 -> v6: flaws get the event they roll at from their own words,
    /// and a rocket flaw a stage; a built rocket's snapshot too.
    /// v8 -> v9: a deficiency's `solved` flag moves from the world's
    /// technology into the player's solved set.
    #[test]
    fn v8_solved_flags_move_to_the_company() {
        use crate::technology::{TechDeficiencyId, TECH_METHALOX};
        let state = GameState::with_money("V8".into(), 1_000_000_000.0, 1);
        let mut raw = serde_json::to_value(&state).unwrap();
        raw["save_version"] = serde_json::json!(8);
        raw["player_company"].as_object_mut().unwrap().remove("solved_deficiencies");
        let techs = raw["technologies"].as_array_mut().unwrap();
        let methalox = techs.iter_mut().find(|t| t["id"] == serde_json::json!(TECH_METHALOX.0)).unwrap();
        let defs = methalox["deficiencies"].as_array_mut().unwrap();
        assert!(!defs.is_empty(), "the fixture tech has deficiencies");
        let solved_id = defs[0]["id"].as_u64().unwrap();
        defs[0]["solved"] = serde_json::json!(true);
        for d in defs.iter_mut().skip(1) {
            d["solved"] = serde_json::json!(false);
        }
        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("v8 save should load");
        let _ = fs::remove_file(&path);
        assert!(loaded.player_company.solved_deficiencies.contains(&TechDeficiencyId(solved_id)));
        assert_eq!(loaded.player_company.solved_deficiencies.len(), 1);
    }

    /// A project's single `technology_id` (an id or null) loads as its
    /// list of technologies.
    #[test]
    fn a_single_technology_id_loads_as_a_list() {
        use crate::technology::TECH_METHALOX;
        let mut state = GameState::with_money("One".into(), 1_000_000_000.0, 1);
        state.player_company.start_engine_project(
            "Old".into(), crate::engine::EngineCycle::GasGenerator,
            crate::engine_project::PropellantPreset::Kerolox, 0.2, None, &state.balance,
        );
        let mut raw = serde_json::to_value(&state).unwrap();
        let ep = &mut raw["player_company"]["engine_projects"][0];
        ep.as_object_mut().unwrap().remove("technology_ids");
        ep["technology_id"] = serde_json::json!(TECH_METHALOX.0);
        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("old shape loads");
        let _ = fs::remove_file(&path);
        assert_eq!(loaded.player_company.engine_projects[0].technology_ids, vec![TECH_METHALOX]);

        let mut raw = serde_json::to_value(&state).unwrap();
        let ep = &mut raw["player_company"]["engine_projects"][0];
        ep.as_object_mut().unwrap().remove("technology_ids");
        ep["technology_id"] = serde_json::Value::Null;
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("null loads");
        let _ = fs::remove_file(&path);
        assert!(loaded.player_company.engine_projects[0].technology_ids.is_empty());
    }

    /// A save written before a technology existed gains it on load.
    #[test]
    fn a_save_without_a_technology_gains_it_on_load() {
        use crate::technology::{TECH_ELECTRIC, TECH_FULL_FLOW, TECH_STAGED_COMBUSTION};
        let mut state = GameState::with_money("Old".into(), 1_000_000_000.0, 1);
        state.technologies.retain(|t| t.id != TECH_STAGED_COMBUSTION && t.id != TECH_FULL_FLOW && t.id != TECH_ELECTRIC);
        let path = temp_path();
        save_game(&state, &path).unwrap();
        let loaded = load_game(&path).expect("loads");
        let _ = fs::remove_file(&path);
        let sc = loaded.technologies.iter().find(|t| t.id == TECH_STAGED_COMBUSTION).expect("added on load");
        assert!(sc.unlocked);
        assert!(!loaded.technologies.iter().find(|t| t.id == TECH_FULL_FLOW).unwrap().unlocked);
        assert!(loaded.technologies.iter().find(|t| t.id == TECH_ELECTRIC).unwrap().unlocked);
        // Deterministic from the seed: the same world gets the same list.
        let fresh = GameState::new("New".into(), 1);
        let fresh_sc = fresh.technologies.iter().find(|t| t.id == TECH_STAGED_COMBUSTION).unwrap();
        assert_eq!(sc.deficiencies.len(), fresh_sc.deficiencies.len());
    }

    /// 24_STRATEGIES.md step 5: a saved world's market names and
    /// pricing come from the current templates on load.
    #[test]
    fn a_saved_market_takes_the_current_name_and_pricing() {
        use crate::contract::MARKET_SMALLSAT;
        let mut state = GameState::with_money("Old".into(), 1_000_000_000.0, 1);
        let m = state.markets.iter_mut().find(|m| m.id == MARKET_SMALLSAT).unwrap();
        m.name = "Rideshare / Smallsat".into();
        for d in &mut m.destinations {
            d.min_payment = 0.0;
            d.rate_per_kg = 15_000.0;
        }
        let path = temp_path();
        save_game(&state, &path).unwrap();
        let loaded = load_game(&path).expect("loads");
        let _ = fs::remove_file(&path);
        let m = loaded.markets.iter().find(|m| m.id == MARKET_SMALLSAT).unwrap();
        assert_eq!(m.name, "Smallsat Launch");
        let leo = m.destinations.iter().find(|d| d.location_id == "leo").unwrap();
        assert_eq!(leo.min_payment, 6_000_000.0);
        assert_eq!(leo.rate_per_kg, 25_000.0);
    }

    #[test]
    fn v7_built_units_take_their_engines_snapshots() {
        use crate::flaw::{Flaw, FlawConsequence, FlawId, FlawPhase, FlawTrigger};
        let mut state = GameState::with_money("V7".into(), 1_000_000_000.0, 1);
        state.player_company.start_engine_project(
            "Lifter".into(), crate::engine::EngineCycle::GasGenerator,
            crate::engine_project::PropellantPreset::Kerolox, 0.2, None, &state.balance,
        );
        let engine = state.player_company.engine_projects[0].design.clone();
        state.player_company.engine_projects[0].flaws = vec![Flaw {
            id: FlawId(5), description: "Turbopump seal leak".into(),
            consequence: FlawConsequence::EngineLoss, activation_chance: 0.3,
            discovery_roll: 0.6, discovered: false, trigger: FlawTrigger::PerFlight,
            phase: FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        }];
        let stage = |id: u64| crate::stage::Stage {
            id: crate::stage::StageId(id), name: format!("S{id}"),
            engine: engine.clone(), engine_count: 1,
            propellant_mass_kg: 50_000.0, structural_mass_kg: 3_000.0, fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        state.player_company.start_rocket_project("Old".into(), vec![vec![stage(1)], vec![stage(2)]], &state.balance);
        let rp = &state.player_company.rocket_projects[0];
        let (project_id, design_id) = (rp.project_id, rp.design.id);
        state.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
            stage_costs: Vec::new(), stage_flights: Vec::new(),
            item_id: crate::manufacturing::InventoryItemId(9), rocket_project_id: project_id, design_id,
            rocket_name: "Old".into(), build_cost: 0.0, revision: 0, rocket_flaws: Vec::new(),
            grounded_until: None, stage_engine_flaws: Vec::new(),
        });
        state.player_company.manufacturing.inventory.stages.push(crate::manufacturing::InventoryStage {
            condition: Default::default(), flights: 0,
            item_id: crate::manufacturing::InventoryItemId(10), rocket_project_id: project_id,
            group_index: 1, stage_index: 0, stage_name: "S2".into(), build_cost: 0.0, engine_snapshot: None,
        });
        let mut raw = serde_json::to_value(&state).unwrap();
        raw["save_version"] = serde_json::json!(7);
        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("v7 save should load");
        let _ = fs::remove_file(&path);

        let rocket = &loaded.player_company.manufacturing.inventory.rockets[0];
        assert_eq!(rocket.stage_engine_flaws.len(), 2, "one snapshot per stage");
        assert_eq!(rocket.stage_engine_flaws[1].flaws[0].id, FlawId(5));
        let stage = &loaded.player_company.manufacturing.inventory.stages[0];
        let snap = stage.engine_snapshot.as_ref().expect("the shelved stage took its engine's flaws");
        assert_eq!((snap.group_index, snap.stage_index), (1, 0));
        assert_eq!(snap.flaws[0].id, FlawId(5));
    }

    #[test]
    fn v5_flaws_get_phases_stages_exposures_and_draws() {
        use crate::flaw::{Flaw, FlawConsequence, FlawId, FlawPhase, FlawTrigger};
        let mut state = GameState::with_money("V5".into(), 1_000_000_000.0, 1);
        let legacy = |id: u64, text: &str| Flaw {
            id: FlawId(id), description: text.into(),
            consequence: FlawConsequence::StageLoss, activation_chance: 0.3,
            discovery_roll: 0.6, discovered: false, trigger: FlawTrigger::PerFlight,
            phase: FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let stage = |id: u64| crate::stage::Stage {
            id: crate::stage::StageId(id), name: format!("S{id}"),
            engine: crate::test_util::kerolox_engine(id, 1.0e6, 1000.0, 300.0), engine_count: 1,
            propellant_mass_kg: 50_000.0, structural_mass_kg: 3_000.0, fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        state.player_company.start_rocket_project(
            "Legacy".into(), vec![vec![stage(1)], vec![stage(2)]], &state.balance,
        );
        let rp = &mut state.player_company.rocket_projects[0];
        rp.flaws = vec![legacy(1, "Separation pyrotechnics fire out of sequence")];
        let project_id = rp.project_id;
        let design_id = rp.design.id;
        state.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
            stage_costs: Vec::new(), stage_flights: Vec::new(),
            item_id: crate::manufacturing::InventoryItemId(9), rocket_project_id: project_id, design_id,
            rocket_name: "Legacy".into(), build_cost: 0.0, revision: 0,
            rocket_flaws: vec![legacy(2, "Interstage buckles under max-Q loading")],
            grounded_until: None,
            stage_engine_flaws: Vec::new(),
        });
        state.player_company.start_engine_project(
            "Igniter".into(), crate::engine::EngineCycle::GasGenerator,
            crate::engine_project::PropellantPreset::Kerolox, 0.2, None, &state.balance,
        );
        state.player_company.engine_projects[0].flaws = vec![legacy(3, "Igniter reliability issue")];

        let mut raw = serde_json::to_value(&state).unwrap();
        raw["save_version"] = serde_json::json!(5);
        fn strip(v: &mut serde_json::Value) {
            match v {
                serde_json::Value::Object(map) => {
                    if let Some(act) = map.get("activation_chance").and_then(|a| a.as_f64()) {
                        map.remove("phase");
                        map.remove("stage_group");
                        map.remove("exposure");
                        // v5 stored the finished probability at exponent 2.
                        let roll = map.remove("discovery_roll").and_then(|r| r.as_f64()).unwrap_or(1.0);
                        map.insert("discovery_probability".into(), serde_json::json!(roll * roll * act.sqrt()));
                    }
                    map.values_mut().for_each(strip);
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut raw);

        let path = temp_path();
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = load_game(&path).expect("v5 save should load");
        let _ = fs::remove_file(&path);

        let f = &loaded.player_company.rocket_projects[0].flaws[0];
        assert_eq!(f.phase, FlawPhase::Separation);
        assert!(matches!(f.stage_group, Some(g) if g < 2));
        assert_eq!(f.exposure, crate::flaw::FlawExposure::Analysis);
        assert!((f.discovery_roll - 0.6).abs() < 1e-9, "draw recovered from the v5 probability: {}", f.discovery_roll);
        let built = &loaded.player_company.manufacturing.inventory.rockets[0].rocket_flaws[0];
        assert_eq!(built.phase, FlawPhase::MaxQ);
        assert_eq!(built.stage_group, Some(0));
        assert_eq!(built.exposure, crate::flaw::FlawExposure::Analysis);
        let e = &loaded.player_company.engine_projects[0].flaws[0];
        assert_eq!(e.phase, FlawPhase::Ignition);
        assert_eq!(e.stage_group, None);
        assert_eq!(e.exposure, crate::flaw::FlawExposure::Integrated);
    }
}

#[cfg(test)]
mod autosave_tests {
    use super::*;
    use crate::game_state::GameState;

    /// A private temp directory per test. Deliberately does *not*
    /// touch `HOME`: `save_dir()` reads it at call time, so mutating it
    /// would be a process-wide change that could race
    /// `test_save_path_sanitization` under the default parallel
    /// runner. The `*_in` variants take the directory instead.
    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rt_autosave_{}_{}_{}",
            tag, std::process::id(), N.fetch_add(1, Ordering::Relaxed),
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Slots fill 1, 2, 3 before anything is reused — so three
    /// autosaves back is always available, not just the latest.
    #[test]
    fn autosave_fills_every_slot_before_reusing_one() {
        let dir = temp_dir("fill");
        let game = GameState::with_money("Rotate Co".into(), 100.0, 1);
        for expected in 1..=AUTOSAVE_SLOTS {
            assert_eq!(next_autosave_slot_in(&dir, "Rotate Co"), expected);
            autosave_in(&dir, &game).expect("autosave should succeed");
        }
        for slot in 1..=AUTOSAVE_SLOTS {
            assert!(
                autosave_slot_path_in(&dir, "Rotate Co", slot).exists(),
                "slot {slot} should have been written",
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// Once full, the oldest slot is the one overwritten.
    #[test]
    fn a_full_rotation_replaces_the_oldest() {
        let dir = temp_dir("oldest");
        let game = GameState::with_money("Rotate Co".into(), 100.0, 1);
        for _ in 1..=AUTOSAVE_SLOTS {
            autosave_in(&dir, &game).unwrap();
        }
        // Make slot 2 the oldest by pushing the others forward.
        let now = std::time::SystemTime::now();
        for slot in [1, 3] {
            let f = fs::File::options().write(true)
                .open(autosave_slot_path_in(&dir, "Rotate Co", slot)).unwrap();
            f.set_modified(now + std::time::Duration::from_secs(60)).unwrap();
        }
        assert_eq!(next_autosave_slot_in(&dir, "Rotate Co"), 2,
            "the oldest slot should be reused first");
        let _ = fs::remove_dir_all(&dir);
    }

    /// The crash save is outside the rotation, so a later autosave
    /// can't overwrite the one file that reproduces the bug.
    #[test]
    fn the_crash_save_is_not_an_autosave_slot() {
        let crash = emergency_save_path("Rotate Co");
        for slot in 1..=AUTOSAVE_SLOTS {
            assert_ne!(crash, autosave_slot_path("Rotate Co", slot));
        }
        assert!(crash.to_string_lossy().contains("crash"));
    }

    /// An autosave is a real save: it round-trips through the same
    /// loader, migrations and all.
    #[test]
    fn autosaves_load_back() {
        let dir = temp_dir("roundtrip");
        let mut game = GameState::with_money("Rotate Co".into(), 100.0, 5);
        for _ in 0..70 {
            game.advance_day();
        }
        let path = autosave_in(&dir, &game).unwrap();
        let loaded = load_game(&path).expect("an autosave must be loadable");
        assert_eq!(loaded.date, game.date);
        assert_eq!(loaded.save_version, SAVE_VERSION);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A v11 save with a mission in the air: the slot that named a role
    /// says how its cargo starts, and the run knows where the cargo is.
    #[test]
    fn contract_slots_from_v11_say_how_they_start() {
        use crate::mission::{ContractSlotId, RoleId, SlotStart};
        let dir = temp_dir("v11");
        fs::create_dir_all(&dir).unwrap();
        let (mut game, script) = crate::game_state::tests::missions::tug_and_comsat();
        game.player_company.mission_scripts.push(script.clone());
        let contract = game.player_company.active_contracts[0].id;
        game.start_mission(&script, &[], &[(ContractSlotId(0), contract)]).unwrap();
        let mut raw = serde_json::to_value(&game).unwrap();
        raw["save_version"] = 11.into();
        for at in ["/player_company/mission_scripts/0", "/mission_runs/0/script"] {
            let slot = raw.pointer_mut(at).unwrap()["contracts"][0].as_object_mut().unwrap();
            assert!(slot.remove("start").is_some());
            slot.insert("aboard".into(), 1.into());
        }
        raw["mission_runs"][0]["contracts"][0].as_object_mut().unwrap().remove("aboard");
        let path = dir.join("v11.json");
        fs::write(&path, raw.to_string()).unwrap();
        let loaded = load_game(&path).unwrap();
        assert_eq!(loaded.player_company.mission_scripts, vec![script]);
        assert_eq!(loaded.mission_runs[0].script.contracts[0].start, SlotStart::Aboard(RoleId(1)));
        assert_eq!(loaded.mission_runs[0].contracts[0].aboard, Some(RoleId(1)));
        let _ = fs::remove_dir_all(&dir);
    }

    /// v13 -> v14: the one booster of a launch record becomes a list.
    #[test]
    fn a_launch_records_booster_becomes_a_list() {
        let mut root = serde_json::json!({ "player_company": { "launch_history": [
            { "booster": "Landed", "booster_reserve_kg": 1200.0 },
            { "booster": { "Crashed": { "reason": "tipped over" } } },
            { "booster": null, "booster_reserve_kg": null },
            {},
        ] } });
        migrate_json(&mut root, 13);
        let lists: Vec<Vec<crate::launch::BoosterRecord>> = root["player_company"]["launch_history"].as_array().unwrap().iter()
            .map(|r| serde_json::from_value(r["boosters"].clone()).unwrap())
            .collect();
        assert_eq!((lists[0].len(), lists[0][0].reserve_kg, lists[0][0].label.as_str()), (1, Some(1200.0), "booster"));
        assert_eq!(lists[1][0].outcome, crate::launch::LandingOutcome::Crashed { reason: "tipped over".into() });
        assert!(lists[2].is_empty() && lists[3].is_empty());
    }
}
