# 25_3 — Reuse: a booster that comes back

Sub-plan of `25_EDL.md` (its steps 10–12). 25_2 gave a stage the way
down: legs, a landing burn with a hover gate, shields and canopies, the
EDL timeline with its flaws, landing records, the capsule and lander
bots. This plan lets a *first* stage use it: fly back after separation,
land, and fly again after refurbishment. The user's answers in
`25_EDL.md` that bind here: no wear (Q6 — a flown unit keeps its flaw
snapshot and nothing ages; refurbishment costs time and money, both
improvable); reuse notably harder than a planetary landing (Q8 — first
recovery ~15 %, with the launch curve's climb); DinoSoar stays
expendable (second round Q5); same abstraction as launch, no new test
actions (Q3).

## 1. What the code gives us

- **The way down on a stage** (`src/stage.rs`): `landing: Option<LandingBurn
  { engines, on }>`, `legs`, `heat_shield`, `recovery` (canopy),
  `fit_edl`; `edl::landing_verdict` (hover / hoverslam / too much
  thrust, through air "a landing burn finishes the job");
  `edl::landing_gravity_loss`; `EdlConfig`.
- **The timeline** (`src/launch.rs`): `ascent_events(groups,
  atmosphere)` — `Separation { group }` fires before the next group
  ignites; `landing_events(atmosphere)` → `Entry?`, `Descent`,
  `Landing`; `roll_event_flaws_in` with `LandingRoll` arming the
  hoverslam words; `LandingRecord` / `LandingOutcome { Landed,
  HardLanding, Crashed }`; `simulate_launch_mission` resolves the whole
  ascent on launch day. `FlightEvent::group` puts EDL events on the
  top group — a flyback booster's go on group 0.
- **Flaws**: `Words::Edl` draws a design's EDL complexity as flaws on the
  way down, `EdlConfig::edl_complexity` a worth per item kind;
  `Feature::{HeatShield, Parachute, Legs, LandingBurn}` gate the words;
  `Arms::HoverslamOver`; `stage_group_for` puts EDL phases on the top
  stage (to change for a flyback stage).
- **Manufacturing** (`src/manufacturing.rs`, `src/company/production.rs`):
  `ManufacturingOrderType::{Engine, Stage, RocketIntegration, Retrofit}`;
  `InventoryStage { rocket_project_id, group_index, stage_index,
  build_cost, engine_snapshot }`; integration waits for one stage of
  each (group, stage) in inventory and consumes them
  (`try_unblock_manufacturing_orders`); `new_stage` prices the EDL kit
  (`edl_hardware_cost`); learning curve by `prior_builds`.
- **Improvements** (`src/project.rs`): `Improvement<K>` found in
  testing, actualised by revision; engines have `EngineImprovementKind`,
  rocket projects have `ImprovementKind = Never` — no rocket
  improvement exists yet.
- **Runtime rocket** (`src/rocket/`): `StageState.propellant_remaining_kg`,
  `burn_sequential`, `GroupPerformance { delta_v_vacuum, gravity_loss,
  accel_m_s2, … }`, `design_ascent` (staging altitude per group).
- **Bots and bands**: `BotTemplate { engines, stages, edl_payload_kg,
  stock_target }`, `BotEdl` per stage, `Tally::landing_outcomes`, the
  `[fleet …]` line with landing figures, `StrategyBands` with
  `LandingBands`.
- **Designer**: the landing editor (`[E] Landing`) per stage; the stage
  line's EDL hint; feasibility notes.

## 2. Design

### 2.1 Flyback on a stage

`Stage.flyback: Option<Flyback { mode: FlybackMode }>` with
`FlybackMode::{Downrange, ReturnToSite}`. A flyback stage must have
legs and a landing burn designed for the launch site's surface
(`LandingBurn.on = earth_surface` from the designer; any surface the
rocket launches from). It needs no shield: a booster separates at
~2 km/s and its entry burn is part of the reserve below. The landing
editor gains a *Flyback* row on a first-group stage (none / downrange
/ return to site); the stage line tags it `ASDS` / `RTLS`; the
feasibility notes show the payload with and without the reserve.

### 2.2 The reserve and the staging point

Where a flyback booster separates is not a number per mode: it falls
out of the ascent the design flies and the way back that separation
leaves it. A first stage built to go most of the way to orbit stages
fast, meets the air fast, and pays for it in entry burn and boost-back
— so it keeps more back and stages slower than it would expendable.
The reserve and the staging point are solved together.

The ascent integrator (`location::ascent`) already carries velocity
and pitch step by step; `AscentGroupResult` gains the group's
`burnout_speed_m_s`, `burnout_pitch_rad` and `downrange_m` (∫ v cos
pitch dt). With those, `edl::flyback_budget(design, payload, cfg)`
iterates:

1. **Stage with the reserve held back.** `design_ascent` with group 0's
   usable propellant reduced by the reserve `R` (0 to start) gives the
   staging state: speed `v_s`, pitch `γ_s`, altitude `h_s`, downrange
   `d_s`. The upper stages' gravity losses move with it — a booster
   that stages lower leaves the upper stage more to do — through the
   same integration the planner already runs.
2. **The way back from there**, each piece from a model the game has:
   - *Boost-back* (return to site only): the horizontal speed to cancel,
     `v_h = v_s cos γ_s`, plus the speed to come back over the distance
     the booster is downrange in the time it has — apogee from
     `v_v = v_s sin γ_s` and `h_s`, the fall from it, `t = v_v/g +
     √(2 h_apo/g)`, `v_back = d_s / t` — so `Δv_bb = v_h + v_back`.
     Downrange: 0.
   - *Entry burn*: the booster comes back into the air at about
     `v_entry = √(v_s² + 2 g (h_s − h_interface))`, the interface at the
     pitch program's schedule altitude (~65 km). The skin it has
     survives `v_skin`, solved from 25_2's heat model with no shield:
     `entry_heat_j_m2(v, β) = wall_heat_capacity_j_m2(skin, material)`
     at the booster's ballistic coefficient (dry + reserve over its base
     area and `capsule_drag_coefficient`, end-on). `Δv_entry = max(0,
     v_entry − v_skin)`. A steel booster survives a faster entry and
     burns less — the material lever, for real.
   - *Landing burn*: what is left to kill near the ground. The booster
     is not at terminal velocity when the burn starts — it comes in
     steep and the air is still thickening — so `Δv_land =
     landing_burn_speed_factor` (1.75, config; Falcon 9's ~300 m/s
     against a ~170 m/s terminal) × `terminal_velocity_m_s(m_land,
     base area, C_d, g, ρ_sea)` + `landing_gravity_loss(earth_surface,
     Δv_land, accel)` + `landing_divert_m_s` (50, the last-second
     correction).
   - The sum × `flyback_margin` (1.1).
3. **The reserve** from the sum by the rocket equation on the booster's
   dry mass and its own Isp: `R = m_dry (e^{Δv/(Isp g)} − 1)`.
4. Back to 1 with another `R`. More reserve → slower staging → less
   to come back from → a smaller reserve needed: the reserve needed
   falls as the reserve held rises, so there is one crossing, found by
   bisection on the tank (step 1 found a plain iteration overshoots —
   a first round that cannot fit asks for the whole tank, the stage
   never lights, and the budget collapses to a landing burn from the
   pad). A booster whose way back needs more than the whole tank has
   no flyback (verdict `NoReserve`).

The result, `FlybackBudget { staging_speed_m_s, staging_altitude_m,
downrange_m, boost_back_m_s, entry_burn_m_s, landing_burn_m_s,
reserve_kg }`, is what the planner, the runtime and the designer read.
The planner sees the reserve as dead mass: `GroupPerformance` for the
group computes its mass ratio on `wet − reserve`, so the payload falls
out of the arithmetic the designer and the bid gate already use. At
runtime `burn_sequential` separates the stage at
`propellant_remaining_kg ≤ reserve_kg`, and the reserve is what the
booster flies back on. The landing editor's Flyback row shows the
budget in words — "stages at 1.9 km/s, 61 km, 70 km downrange;
boost-back 1 250, entry 410, landing 340 m/s; reserve 9.4 t; payload
2.1 t (3.4 t expendable)" — so the player sees what their first stage
is buying and paying.

### 2.3 The booster's landing is part of the ascent

The booster's flight lasts minutes, so it resolves where the ascent
does: in `simulate_launch_mission`, right after `Separation { 0 }`, a
flyback group rolls its own `landing_events(true)` — `Entry` (the
entry burn through air: no shield words, `Feature::BoostBack` words),
`Descent`, `Landing` — on *group 0's* flaws, with the `LandingRoll`
armed by the booster's own landing burn (its hover excess judged at
the reserve mass), while the upper stages fly on untouched. The
`LaunchSimResult` carries a `booster_landing: Option<LandingRecord>`;
`launch_mission` emits `Landed` / `LandingFailed` for the booster
beside the launch's own events, pushes the record onto
`landing_history`, and shows it in the launch result popup ("booster
landed on the ship" / "booster lost: …"). The flight review covers the
booster's EDL phases when it flew them.

A `Downrange` landing needs somewhere to land: a **recovery ship**,
a company asset (`Company.recovery_ships: Vec<RecoveryShip {
name, busy_until: Option<GameDate> }>`, `FlybackConfig::ship_cost`
~$30M, `ship_turnaround_days` 14; a *Buy ship* action on the
Manufacturing screen, ships listed with their state). A downrange
launch takes a free ship on launch day and marks it busy for the
turnaround — the tow back and the next sortie — so a second booster
within the fortnight needs a second ship; without a free ship the
Fly/launch check refuses a downrange flyback the way it refuses a
missing landing burn, and the manifest says which day one comes free.
`ReturnToSite` needs nothing but the propellant. No sea state in this
pass (25_EDL §3 idea, later).

### 2.4 What comes back

- `Landed`: the stage returns to inventory as an `InventoryStage` with
  `flights: u32` (+1) and `condition: StageCondition::Flown` — it must
  be refurbished before integration takes it. It keeps its
  `engine_snapshot` (the engines it flew, flaws and all — the unit's
  snapshot is the unit's: no wear, Q6) and its `build_cost` is the
  original's, so the *next* rocket's cost is S2 + integration +
  refurbishment.
- `HardLanding`: recovered, `condition: Damaged` — refurbishment work
  × `FlybackConfig::damaged_work_multiplier` (2.0).
- `Crashed`: lost; a `LandingRecord` and the landing history say so;
  the launch itself is judged on its payload as today.

### 2.5 Refurbishment

`ManufacturingOrderType::Refurbish { stage_item, … }`: work =
`FlybackConfig::refurbish_work_fraction` (0.3) × the stage's build work
× (1 + `refurbish_complexity_factor` (0.05) × the rocket project's
complexity) × the damage multiplier × the learning curve at the
stage's build count; materials =
`refurbish_material_fraction` (0.1) × the stage's material cost; one
line, like a stage build. On completion the stage's `condition`
becomes `Ready` and integration consumes it in preference to building
a new one (`order_rocket_build` skips the stage order for a (group,
stage) with a ready flown unit in stock, as it skips engines in
stock). The inventory pane lists flown stages with their flight count
and condition, `[R]` orders refurbishment; auto-build refurbishes
before it builds.

### 2.6 Turnaround — later

Refurbishment time improvable by research (`25_EDL.md` Q6) waits for
rocket improvements in general (rocket projects have `ImprovementKind
= Never` today; a `Turnaround` vein would be their first, and giving
rockets improvements is its own plan). In this pass the fractions are
balance config; the learning curve already shortens a stage's build
work with `prior_builds`, and a refurbishment counts as a build of
that stage for it. Noted in ROADMAP under the EDL line.

### 2.7 Flaws of coming back

`Feature::BoostBack` on a design with a flyback stage; a pool of
booster words in all three phases — the flip and the boost-back burn
(`Entry`: "grid fins stall in the flip", "entry burn relights late,
booster overheats"), the descent ("entry burn cuts off early",
"fins saturate in the transonic"), the landing ("landing burn relights
on two of three", "leg crushes on the ship's deck", "booster tips
over after touchdown") — Integrated/Analysis exposure, the hoverslam
words armed as today. The worth: `EdlConfig::edl_complexity.boost_back`
(to measure; 4 to start), drawn with `Words::Edl` onto *the flyback
stage's group* (`stage_group_for` learns that EDL words gated on
`BoostBack` live on group 0). The ground finds these slowly and the
launch's flight review covers them only after a booster has flown
them — "notably harder, with lots of launches to get it to work the
first time" (Q8).

### 2.8 Bots and bands

`reuse`: the medium bot's engine families on a first stage with legs,
a landing burn and `Downrange` flyback, more propellant under it to
keep ~2.5 t to LEO (sized by probe), one recovery ship bought when
the rocket reaches testing; the policy refurbishes and re-integrates
by rule (auto-build does it). Measured 200 × 8 and banded under the
measurement: fleet bands, landed-in-N-worlds, intact rate with a
ceiling, and the first-recovery rate (~15 % was the guess). The other
bots unchanged (oracle). DinoSoar expendable.

### 2.9 Saves and UI

New optional fields default (`flyback`, `flights`, `condition`,
`recovery_ships`); no migration. The Report shows booster landings in
the landing history; the Launches tab's result line names the booster
outcome; the designer's stage line and feasibility carry the tags and
the two payload figures; the Manufacturing screen lists flown stages
and the ship.

## 3. Steps (one commit each, each asked)

1. **Flyback and the staging point.** `Stage.flyback`,
   `FlybackConfig`, the integrator's burnout speed, pitch and
   downrange, `edl::flyback_budget` and its fixed point, the planner
   and runtime honouring the reserve, the `NoReserve` verdict, the
   landing editor row with the budget in words, tags and feasibility
   figures. Oracle identical (no design has it; the integrator's new
   outputs change no existing number); render smoke. A probe prints
   the budget for a Falcon 9 replica (`tests/probes.rs falcon9`):
   staging ~1.7–2.3 km/s, boost-back ~1 km/s, entry ~0.5, landing
   ~0.3 are the real figures to land near.
2. **The booster lands.** EDL events after `Separation { 0 }` in the
   launch sim, `Feature::BoostBack` and its pool, the `boost_back`
   worth, the booster's `LandingRecord`, events and popup; the
   recovered stage into inventory with `flights` and `condition`; the
   recovery ships with their turnaround. Oracle identical.
3. **Refurbishment.** The order type, pricing with the learning
   curve, the inventory pane, integration preferring a ready flown
   stage, auto-build refurbishing before it builds. Oracle identical.
4. **The reuse bot and bands.** Template, ship purchase, sizing probe,
   200-seed measurement, bands; record; `git mv` to `docs/plans`.

## 4. Questions

1. **The recovery ship** (§2.3): a company asset bought once (~$30M,
   no sea state, no per-landing fee), or keep downrange landings
   abstract and free for now? I lean to the ship: it makes
   "downrange or return to site" a real investment decision, and it
   is a counter and a price.
   USER:  It's some complexity but its sort of cool so lets go with it.  I think
   it might be better to have potentially multiple ships with cooldowns on each.
   CLAUDE: Ships it is, as a list with a turnaround each (§2.3): a
   downrange launch takes a free ship for `ship_turnaround_days`, a
   second booster inside that needs a second ship.
2. **Reserve Δv** (§2.2): downrange 1 000 m/s, return to site 2 000
   m/s, plus the landing's gravity loss from the physics — Falcon 9's
   entry + landing burns are ~1 km/s, boost-back adds ~1 km/s. Right
   starting numbers?
   USER:  Lets actually try to do the calculations for this.
   CLAUDE: §2.2 is now the calculation: the staging point and the
   reserve solved together from the ascent the design flies. The
   integrator reports where group 0 burns out (speed, pitch, altitude,
   downrange); boost-back is the horizontal speed to cancel plus the
   speed to come back over the downrange distance in the fall time;
   the entry burn is what brings the booster's return speed down to
   what its skin survives, from 25_2's heat model with no shield (a
   steel booster burns less); the landing burn is a factor over
   terminal velocity plus the gravity loss and a divert allowance; the
   rocket equation turns the sum into a reserve, and the ascent is run
   again with it held back until it settles. A first stage built to
   go most of the way to orbit meets the air faster, pays more, and
   stages slower than it would expendable — the convergence you
   expect. Two fudge constants remain, named as such:
   `landing_burn_speed_factor` and `flyback_margin`.
3. **A hard landing of a booster** (§2.4): recovered but damaged
   (refurbishment ×2), or lost? I lean to recovered: it keeps the
   three outcomes meaningful for a booster as they are for a lander.
   USER:  Sure.
4. **Turnaround as the first rocket improvement** (§2.6): roll it only
   for designs with a flyback stage, so expendable projects' streams
   and the launch bands stay exactly where they are? Giving every
   rocket project improvements is a different plan.
   USER:  Lets have this wait for rocket improvements in general.
   CLAUDE: Dropped from this plan (§2.6): the fractions are config,
   the learning curve counts a refurbishment as a build; a Turnaround
   vein comes with rocket improvements, noted in ROADMAP.
5. **Booster entry** (§2.3): no shield and no burn-through for a
   booster (a 2 km/s separation is far under any shield rating); the
   `Entry` event is where the entry-burn flaws roll. Agree?
   USER:  Yes
6. **The reuse bot's shape** (§2.8): the medium vehicle made
   recoverable (downrange) is the clean comparison against the
   expendable medium bot — same engines, same market, the booster's
   return the only difference. Or should it fly a bigger first stage
   so its payload matches the medium's exactly?
   USER:  Lets to the same size.
   CLAUDE: The medium vehicle as is, with a flyback first stage: the
   payload it gives up is the measurement.
7. **Fairing recovery** stays out of this pass (25_EDL §3 idea)?
    USER:  Right.
8. **Engines on a flown booster**: the recovered stage keeps its
   engines (no engine rebuild), and the reused engines carry their own
   flaw snapshot. A flaw found on them in flight is fixed on the
   engine *project* by revision, but the flown unit still has it until
   a retrofit (as today for built units). Fine?
   USER:  Yes
9. **The two constants** (§2.2): `landing_burn_speed_factor` 1.75 and
   `flyback_margin` 1.1 are the fudge in an otherwise derived budget.
   The Falcon 9 probe is the check: if the replica's budget lands near
   1 km/s boost-back, 0.5 entry, 0.3 landing, they stay; if not, which
   would you rather move — the factor, or the drag coefficient the
   booster enters with (today the capsule's 1.5, end-on)?
   CLAUDE (step 1): the replica flown back downrange stages at
   2.5 km/s and does 15.8 t to LEO against the real 15.6 t, with a
   322 m/s landing burn (real ~300) — the aggregate the economy reads
   is right, so the constants stay. The split leans on the entry burn
   (1.1 km/s against the real ~0.6: the 25_2 skin model, built for
   capsules, has a bare aluminium booster surviving 1.4 km/s where
   Falcon's hardened base takes ~1.9), and the return to site's
   boost-back is high (1.9 km/s against ~1.1) because the pitch
   program ends 30° above the horizon where a real RTLS flight lofts
   to shorten the way back. Both are model shape, not constants; the
   record keeps the figures to tune against if reuse turns out too
   dear or too cheap.
10. **Where the budget is judged.** The planner computes capability
    per payload; the budget depends on the payload through the ascent
    (a heavier payload stages the booster lower). Solve it per
    capability query (a few integrations each, cached with the
    performance memo), or once per design at `edl_payload_kg` /
    the designer's payload? I lean to per query: it is the honest
    number and the cache already exists.
    CLAUDE (step 1): fitted on the stage like the shield — once per
    design, at the designer's payload (`refresh_derived`), stored as
    `Flyback.reserve_kg` with its budget — so the planner, the runtime
    and the bid gate read one number and the design's fingerprint
    carries it. The flight (step 2) judges the booster at the payload
    actually flown: a lighter manifest stages faster than designed and
    the fixed reserve may come up short, which is a crash with its
    reason, not a silent fix.

11. **The reserve after a design change** (step 4): the daily engine
    sync (`refresh_rocket_engines`) now solves a flyback booster's
    reserve again whenever it changes a stage's engine, at an *empty*
    manifest — the flight that asks the most of the way back — since
    the design does not remember the payload the designer fitted it
    at. Without this, three quarters of the reuse bot's late losses
    were "reserve short" after an engine uprate. For a player's design
    this means an uprate can grow the reserve past what they chose
    and cost payload, visibly in the designer, rather than lose the
    booster. Should `Flyback` remember its design payload (a field,
    `fitted_at_kg`) so the refit keeps the player's choice instead?
    USER:
12. **The reuse bot's pricing** (step 4): bidding cost-plus at the
    default margin, the reuse bot sells a flight for $21.5M that the
    medium bot sells for $34.6M, so it ends 8 years with $213M against
    the medium's $309M despite a vehicle at half the cost. That is the
    bot's rule (price from cost), not reuse's worth; a reuse bot that
    priced to the market would keep the difference. Leave the bot
    honest and band what it does, or give it a higher margin?
    USER: Just leave it as cost-plus.

## 5. Record

**Step 1 — flyback and the staging point.** `LandingBurn.flyback:
Option<Flyback { mode, reserve_kg, budget }>` with `FlybackMode::{
Downrange, ReturnToSite}` (tags `ASDS` / `RTLS`); `Stage::{flyback,
flyback_reserve_kg, usable_propellant_kg, burnout_mass_kg}`; the
delta-v, the burn phases, the ascent integration and the flying
rocket all end a burn at the burnout mass on the usable propellant
(`StageState.reserve_kg`, `usable_kg`), so a design without a flyback
is byte-identical (100-seed oracle). `AscentGroupResult` gains
`burnout_speed_m_s`, `burnout_pitch_rad`, `downrange_m`.
`edl::flyback_budget_at` prices the way back from a staging state
(boost-back = horizontal speed + downrange over the fall time; entry
burn = fall speed at the interface less `skin_entry_speed_m_s`, the
cube root of the wall's capacity over the β v³ heat; landing = factor
× terminal velocity + gravity loss + divert; × margin; rocket
equation to a reserve); `edl::fit_flyback` bisects the reserve on the tank with
`design_ascent` to the crossing (the user's Lofter found the plain
iteration overshooting on a return to site: "stages at 0.0 km/s");
`edl::flyback_verdict` (`NotFirstStage`, `NoBurn`, `NoLegs`,
`NoReserve`, `Ok(budget)`). `FlybackConfig { entry_interface_pressure_pa
50, landing_burn_speed_factor 1.75, landing_divert_m_s 50,
flyback_margin 1.1, max_iterations 8 }`. The landing editor's sixth
row sets it on a first stage (a landing burn on the launch site is
added if there was none; the burn keeps the site), `refresh_derived`
fits it on the whole stack, the editor shows the budget in words and
the payload with the booster coming back against expended, the stage
line tags it. Falcon 9 replica (real dry masses, 10 t): expendable
17.7 t LEO; downrange — stages at 2.5 km/s, 76 km, 80 km downrange,
entry 1 104, landing 322 m/s, skin survives 1 422 m/s, reserve 16.4 t,
15.8 t LEO (real 15.6); return to site — stages at 1.9 km/s, boost-back
1 873, entry 791, landing 322, reserve 47.3 t, 13.0 t LEO. Checks: the
booster's budget fits, is a fixed point, RTLS costs more and stages
slower, steel burns less on entry, the reserve comes out of the
payload, verdicts for a wrong stage and no legs; the reserve is not
burned on the way up and the stage leaves at it; the editor row with
the launch-site burn and the stage above refused; render smoke.

**Step 2 — the booster lands.** `FlightEvent::{BoosterEntry,
BoosterDescent, BoosterLanding}` are the first group's events
(`group()` 0, phases Entry / Descent / Landing, "booster entry" in the
record), so the flight review covers them on the booster's hardware;
`simulate_launch_mission` takes the whole `BalanceConfig` and, after
`Separation { 0 }`, `fly_booster_back` resolves the way back on a copy
of the vehicle as it separated: the budget at the payload actually
flown (`flyback_budget_at` from `design_ascent`) against the reserve
held (`ve·ln((dry + reserve)/dry)`), a shortfall a crash with its
reason; then the three events rolling the first group's flaws, the
hoverslam words armed by the booster's own touchdown
(`verdict_for_excess_on_legs` at dry mass), a stage loss or no engine
left a crash, a degradation a hard landing. `LaunchSimResult.booster_
landing: Option<BoosterLanding { stage_index, mode, outcome,
flaws_activated }>`, `LaunchRecord.booster: Option<LandingOutcome>`
(the launch popup's line). `launch_mission` → `booster_came_back`: a
`LandingRecord` named "<rocket> booster" into the landing history,
`GameEvent::BoosterRecovered { flights }` / `BoosterLost` (the landing
popup opens on them; the sim tallies them as `booster_outcomes`), the
ship busy for `ship_turnaround_days`, and the stage back on the shelf
as an `InventoryStage` with `flights` and `condition:
StageCondition::{Flown, Damaged}` (`Ready` is a new or refurbished
unit; `stage_count` / `take_stage` see `Ready` only, so integration
waits for step 3), its cost from `InventoryRocket::stage_cost`
(`stage_costs` / `stage_flights` recorded at integration, a dry-mass
share for older rockets), its engine snapshot kept. Recovery ships:
`Company.recovery_ships: Vec<RecoveryShip { name, busy_until }>`,
`buy_recovery_ship` (`FlybackConfig::ship_cost` $30M, `[S] Ship` on
the Manufacturing tab, which lists them and the flown stages),
`GameState::launch_blocker` refusing a downrange flyback without a
free ship (the manifest says which day one is back, or to buy one).
Flaws: `Feature::BoostBack` on a design whose first group flies back;
19 booster entries across the three phases (the flip and the entry
burn, fins and the deck, the relight at speed; three armed over a
hoverslam) requiring it; `Words::Booster` draws them and only them,
always onto group 0; `edl::booster_complexity` = `boost_back` worth
(4, `EdlComplexity`) + the booster's legs and landing burn, drawn by
`generate_booster_flaws` after the design's other counts
(`Designable::booster_flaw_complexity`); a modification that changes
the first stage's flyback rolls a booster word. 100 seeds
byte-identical (no design has a flyback). Checks: the booster comes
back after separation — record, event, flown stage on the shelf and
not ready, ship busy and free again after the turnaround, the
booster's events on the first group, the launch refused without a
ship; a certain landing flaw on the first group loses the booster
alone, is found, and the launch still goes; a short reserve is a crash
that says so; booster words need `BoostBack`, live on group 0, and are
never drawn by the top stage's EDL count or by a launcher.

**Step 3 — refurbishment.** `ManufacturingOrderType::Refurbish {
rocket_project_id, stage: InventoryStage }` holds the unit off the
shelf while the work runs (`type_label` "Refurbish", `parent_rocket`
the stage's project, no prerequisites). `ManufacturingOrder::
new_refurbish`: work = `refurbish_work_fraction` (0.3) × the stage's
build work × (1 + `refurbish_complexity_factor` (0.05) × the rocket
project's complexity) × `damaged_work_multiplier` (2.0, `Damaged`
only) × the learning curve at the design's build count; parts =
`refurbish_material_fraction` (0.1) × the stage's own material cost
(tank, assembly, EDL hardware — not the engines) × the same learning;
all four on `FlybackConfig`. On completion the stage comes back
`Ready` with its flights and its engine snapshot, costing what the
refurbishment cost — §2.4's pricing, so the next rocket is the other
stages plus integration plus the refurbishment; step 4 corrected an
accumulation here that had the booster's build priced over again (`ManufacturingEvent::StageRefurbished` →
`GameEvent::StageRefurbished { stage_name, flights }`; ordering emits
`GameEvent::RefurbishOrdered { stage_name, flights, cost }` and pays
the parts). `Company::order_refurbish_stage(item_id)` (a refurbishment
is a build of the design for the learning curve: `rocket_build_counts`
+1), `refurbish_flown_stages(Option<project>)`;
`uncommitted_flown_stages(rp, gi, si)` = ready flown on the shelf
(`Inventory::ready_flown_stage_count`) + in refurbishment
(`Manufacturing::stages_in_refurbishment`) − the waiting integrations
of the project with no stage order of their own for the slot;
`order_rocket_build` snapshots it per slot and skips the stage order
*and its engines* for a slot it fills; `auto_reorder_rockets` sends a
project's flown stages to the shop before it counts stock and orders.
UI: the Manufacturing tab lists refurbished units ("ready for flight
N") beside the flown ones, refurbish orders draw green, `[F] Refurb`
refurbishes every flown stage on the shelf (the plan said `[R]`, but
`R` is Rush on that tab). 100 seeds byte-identical (no flown stage
exists in the sim yet). Checks: a flown stage is priced as above and a
damaged one at twice on the shortened curve, the parts are paid on
order, the unit is off the shelf and counts as supply while in the
shop, and comes back ready with its flights and a larger cost; a build
with a ready flown S1 in stock orders no S1 and none of its engines,
a second build orders its own, and the rocket integrated from it
carries `stage_flights[0] == 1`; auto-build refurbishes before it
orders and the build counts on the unit; `F` on the Manufacturing tab
orders the refurbishment and the pane shows the unit before and the
order after.

**Step 4 — the reuse bot and bands.** `BotEdl.flyback:
Option<FlybackMode>`; `build_template` puts a landing burn on the
launch site with the flyback on such a stage and solves the reserve
on the finished stack at an empty manifest (`edl::fit_flyback` at
0 kg: the test mass is the flight that stages fastest). `REUSE`
("reuse", RLV-1): the medium vehicle's size — 90 t under the booster,
the hydrolox upper under 15 t — but the medium's two 900 kN boosters
cannot set a 7 t stage down (one at minimum throttle is 60 m/s² over
gravity, three times the hoverslam ceiling), so the booster family is
the same kerolox gas generator at a ninth of the thrust, nine to a
stage: 200 kN × 9, legs, downrange flyback, a 7.0 t reserve, staging
at 2.6 km/s, an entry burn of 1.37 km/s, a 5 m/s² hoverslam, 3.4 t to
LEO. `maybe_buy_ship`: one recovery ship once auto-build is on and the
money is there. The sim tallies `booster_outcomes` into the summary
line (`boosters N (M back) RRX…`) and a footer curve by flyback
ordinal (`booster_curve_line`); `sim_bands` reads them as
`booster_figures` in the fleet line and `BoosterBands { worlds,
recovered min/max }`. Two corrections the measurement forced: a
refurbished stage's cost is the refurbishment's, not accumulated
(§2.4; the unit cost had been $24M against the medium's $17M, and the
bids with it); and `refresh_rocket_engines` refits the flyback reserve
when it changes a stage's engine (Q11) — before it, late losses were
"reserve short" after engine uprates, the recovery curve plateaued at
76 % and no knob moved it. After both, by boost-back worth (200 × 8,
first / second / third / fourth-and-later recovery): 4 → 71 / 86 / 96
/ 100 %; 8 → 57 / 76 / 87 / 99 %; 12 → 46 / 68 / 78 / 98 %; 20 → 29 /
54 / 68 / 97 %; 30 → 16 / 27 / 48 / 94 %. Thirty chosen by the user
("way too easy" after playing steps 2–3; the §2.8 guess of 15 % for
the first recovery lands here). Measured at 30: bankrupt 8/200,
profitable year 193/200, median 16 launches, aggregate 90.7 %, a
booster back in 199/200 worlds, 81.9 % of flybacks recovered, unit
cost $12.7M against $25.7M a flight (the medium bot: $17.3M against
$34.6M, Q12). Bands under it: bankrupt ≤ 10 %, profitable year ≥ 90 %,
median ≥ 12, aggregate ≥ 85 %, a booster back in ≥ 180 worlds,
recovered 70–95 %. The other bots: 100 seeds byte-identical. Probes:
`reuse_bot_vehicle` (the stack, the budget, the touchdown verdict),
`reuse_bot_booster_losses` (loss reasons by ordinal over six worlds).
Checks: the bot's booster has legs, a burn on the launch site and a
downrange flyback whose reserve fits, and it buys one ship and only
one; an engine change through the sync refits the reserve and the
verdict stays Ok.
