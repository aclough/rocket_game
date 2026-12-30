# 28 — Nonlinear staging and cargo transfer: the concepts

ROADMAP "Later": *cargo transfer between spacecraft* and *nonlinear
staging*, pinned together during 25_2. This pass is not a design. It
names the concepts so the design can be argued in their terms.

## 1. What we already have

- **Vehicle.** A `RocketDesign` flown as a `Rocket`: a linear stack of
  stage groups, the lowest attached group burns, stages in a group
  fire in parallel. Nothing below changes this.
- **Carrying.** `Payload::Spacecraft { design, rocket, nested_payloads,
  deploy_at, .. }`: a whole vehicle, with its flaws, riding as another
  vehicle's payload, nested to any depth (the CSM carries the LEM).
- **Split.** A carried vehicle leaves: automatically on arrival at its
  `deploy_at`, or by the player's undock. It becomes a `Spacecraft` in
  the fleet at that location.
- **Join.** The docking action: a spacecraft at the same location goes
  aboard another as a `Payload::Spacecraft` with `deploy_at: None`.
- **A branch that flies itself.** The flyback booster (25_3): it
  separates, flies its own way down inside the launch, and its outcome
  is its own. The one place a flight already forks.

What is fixed today: in any group of vehicles travelling together,
**the outermost one drives, always**. The carried ones are mass.

## 2. The concepts

**Assembly.** The vehicles travelling together as one body: today's
carrier plus everything nested in it. Its mass is the sum; its location
is one location. An assembly of one is a plain spacecraft.

**Driver.** The member whose engines fire for a leg. Everyone else in
the assembly is cargo for that leg. Today the driver is whoever is
outermost; that is the assumption to drop.

**Hand-over (the inversion).** The driver changes at a location and
nobody leaves. The ion tug drove the cruise with the lander as cargo;
at the destination the lander drives with the tug as cargo, or leaves
it. No new vehicle shape: the *relationship* turned over. "Parallel
stages where one or the other fires" is this, said about vehicles
instead of stages.

**Split.** A member (with whatever it carries) leaves the assembly at a
location and is its own assembly from then on. Exists.

**Join.** Two assemblies at the same location become one. Exists as a
manual action between flights; not yet as a step inside a mission.

**Cargo.** Mass that is not a vehicle: a contract's payload, a sample.
It belongs to one member. **Transfer** moves it between members while
they are joined. A sample picked up on the surface is cargo that comes
into being at a place; delivering it is the contract.

**Mission plan.** Today: one route for one assembly, with `deploy_at`
marks. What these cases need is a short script of steps over the
assembly:

| step | what it does | exists today |
|---|---|---|
| Burn a leg | the named driver pays the delta-v for the whole assembly | yes, driver implied |
| Hand over | change the driver | no |
| Split | a member leaves, and may have steps of its own | deploy only, no steps after |
| Wait | an assembly holds at a location (power, boiloff, endurance flaws) | parked fleet |
| Join | two assemblies of this mission meet and merge | manual, between flights |
| Transfer | cargo moves between members | no |
| Land / ascend | EDL or launch by the driver, with who is aboard | yes, driver implied |

A split makes the script fork; a join closes the fork. Between the two
the branches run on the same calendar.

**Who decides the driver.** Two ends of a dial. The player authors
every step. Or the planner picks: for each leg, the member that *can*
do it (a low-thrust member cannot land or lift off; a landing needs the
hardware) and does it for least propellant, handing over where the
answer changes — "inverts automatically at the correct point". The
middle is the planner proposing and the player overriding.

## 3. The cases, said in these terms

- **Ion cruise, hypergolic landing.** Assembly {tug, lander}. Tug
  drives to the destination's orbit; hand over; lander drives the
  landing, tug as cargo or split off and waiting.
- **Apollo.** Assembly {CSM {LEM}}. CSM drives to lunar orbit; split
  LEM; LEM lands, ascends; join; transfer crew or sample; split LEM for
  good; CSM drives home and lands.
- **Asteroid sample return** (the contract waiting on this). Booster to
  orbit; tug drives out carrying the lander; split; lander down, sample
  becomes its cargo, lander up; join; transfer; tug drives home.
- **Two launches, one mission.** A tug already parked in orbit and a
  lander launched later: the join is between flights. The same step,
  just not inside one launch — this is "cargo transfer between
  spacecraft" in the roadmap's words.
- **Flyback booster.** Already a split with a branch of its own steps
  and no join. Evidence the fork is expressible; possibly the place to
  generalise from.

## 3b. Hand-over against parallel stages

The other way to get "one or the other fires": keep one vehicle, let a
stage group hold stages that do not all fire together, and have a
heuristic pick the subset for each leg. The two differ in where the
unit boundary sits — inside one design, or between vehicles at mission
time. The heuristic for *which engines fire on this leg* is needed in
both.

**Parallel stages with a firing heuristic.**

- For: one vehicle and one project. An ion probe with a landing
  thruster is physically one spacecraft: one design, one flaw pool,
  one test campaign, one build, its whole budget on one designer
  screen.
- For: a small data change. `burn_phases` already takes a set of
  stages firing together; selection goes from "everything in the
  group" to "a subset", and power, EDL and mass stay single-vehicle.
- For: no mission script. The rule is local to a leg: only stages with
  the thrust may land or lift off, low thrust is allowed on spiral
  legs, the best Isp wins among the eligible.
- Against: it cannot put parts in different places. Apollo and the
  sample return need the lander away from the carrier and back, so
  split, join and transfer still get built, as a second mechanism.
- Against: jettison gets murky. Today a dry stage drops. An idle stage
  that is dry, or a full one better left in orbit, needs new rules —
  and "leave it in orbit" is a split again.
- Against: opacity. Which engine fired can surprise, and delta-v stops
  being one number, since the order of burns changes the mass each
  engine pushes.
- Against: no reuse across missions. A tug serving several landers
  cannot exist as a stage.

**Hand-over between vehicles.**

- For: one concept covers every case in §3, including the contract
  that is waiting, on nesting, deploy and docking that exist.
- For: each vehicle keeps its identity — project, flaws, improvements,
  and a life after the mission.
- For: explicit. Who is driving is a fact on the screen, not an
  inference.
- Against: two projects for what feels like one probe — two design
  efforts, two test campaigns.
- Against: the designer cannot judge the combination without a new
  assembly preview.
- Against: more interface. A driver in the mission flow, even when the
  planner fills it in.

**Where this leans.** Split and join are required regardless: the
sample return needs them. Once they exist the hand-over is nearly
free, and parallel stages would be a second way to say something the
game can already say; they win only if the single-design probe matters
enough on its own to carry both. Either way, write the firing
heuristic against an abstract *propulsion unit* (what it can push,
at what thrust and Isp, with what on board) so it does not care which
model supplies the units.

## 4. What each existing system has to learn

- **Delta-v and reach.** The payload table and the designer preview
  judge one vehicle with dead mass on top. They need to judge an
  assembly under a plan: this driver, this cargo, per leg.
- **Flaws.** Flight flaws roll for the driver's firing groups on its
  legs; endurance flaws run per day for every member, driving or not.
  A member lost takes what it carries.
- **Power.** The stack sheds its lowest group to stay lit (26 §5b).
  Whether members of an assembly share power, and what a cargo member
  draws while dormant, is undecided.
- **EDL.** The driver's shield, legs and burn, sized for everything
  aboard at that moment.
- **Contracts.** "Bring cargo that originates at X to Y" as a
  destination kind; today a contract is mass delivered one way.
- **Bots and bands.** A template that uses a hand-over or a join, once
  a contract needs one.

## 5. Left out on purpose

Two members firing at once; crossfeed; propellant moving between
members (the depot loop, further down the roadmap); assembling one
vehicle from parts in orbit; crew as a thing distinct from cargo.

## 6. Questions

1. **Is "assembly + driver + hand-over" the right centre?** It keeps
   every vehicle a plain stack and puts all the nonlinearity in who is
   driving and who is aboard, built on `Payload::Spacecraft`.
   USER:  Lets avoid handover consideration for now, we'll just worry about
   being able to plan multi-stage Apollo style missions and choose how to handle
   this part later.
   CLAUDE: Parked. §7 is fixed hierarchy only: the outermost vehicle
   drives, as today. §2's hand-over and §3b stay as the record.

2. **Hand-over without a split:** when the lander takes over, does the
   nesting literally invert (the lander's record now carries the tug),
   or does the assembly become a flat list of members with a driver
   mark? The flat list is the bigger data change and reads simpler.
   USER:  Defer hand-over for now.
   CLAUDE: Deferred with Q1.

3. **Who decides the driver** (§2): authored, solved, or proposed and
   overridable? And is a mission scripted in full before launch, or
   step by step as today's fly-again-from-the-fleet?
   USER:  We want the user to be able to script the whole thing before launch
   and ideally re-use the same script for similar missiosn in the future.
   CLAUDE: §7.1–7.3: a named, saved script over *roles* (which design
   flies each part), checked step by step before launch and run by the
   game afterwards; the same script launches again with fresh units.

4. **Join inside a mission** needs two branches on one calendar and
   one waiting for the other. Is a rendezvous free and certain once
   both are at the location, or does it cost time, delta-v or risk?
   USER:  Let's add a low stakes flaw here that just burns some extra delta-v
   rather than anything more serious.
   CLAUDE: §7.5. One thing to settle there (Q10): whether docking needs
   a fitting on the design, which is also what decides who can draw the
   flaw.

5. **Cargo that originates somewhere** (a sample): just mass with a
   contract id that appears on landing, or something with more to it?
   USER:  Eventually we'll want to be able to carry things like, e.g., 4 tons of
   lunar regolith.  So probably something more in terms of tagging.
   CLAUDE: §7.6: cargo carries a kind and an origin, not just a mass, so
   "4 t of lunar regolith" is something a contract can ask for and a
   depot can later hold.

6. **First slice.** The smallest thing worth playing: I'd guess the
   hand-over alone (ion cruise, hypergolic landing) on today's
   step-by-step missions, then split-and-rejoin, then the sample
   contract. Or lead with the contract?
   USER:  Let's just skip handover for now, we'll just do rockets carrying
   rockets in a fixed heirarchy.  But lets start on a way to plan split and
   rejoin missions ahead of time.
   CLAUDE: That is §7, with the steps in §7.7 and new questions in §8.

## 7. Mission scripts (fixed hierarchy)

Scope after Q1–Q6: rockets carry rockets, the outermost drives, and a
mission that splits and rejoins is written down before launch, checked,
run by the game, and kept for next time.

### 7.0 What the code is short of today

- A carried vehicle is released only at the carrier's **final**
  destination (`deploy_at` anywhere else is kept aboard: "Phase 2").
- The launch manifest packs carried rockets **one level deep** ("no
  recursive picking yet"); the CSM-carries-LEM nesting exists in the
  data and in tests, not from the launch screen.
- Dock and undock are manual actions on parked spacecraft; nothing
  sequences them.
- `Mission { destination, itinerary: via + dwell }` is the one
  multi-stop shape: a single vehicle out, a wait, and back.
- Cargo is `ContractDelivery { contract_id, payload_kg }`: mass that
  only ever goes one way.

### 7.1 The script

```rust
pub struct MissionPlan {
    pub name: String,
    pub roles: Vec<Role>,
    pub steps: Vec<Step>,
}

/// A part in the mission and the design that plays it.
pub struct Role {
    pub name: String,                    // "CSM", "Lander"
    pub project: RocketProjectId,
    pub start: RoleStart,
}
pub enum RoleStart {
    OnPad,                               // a unit from inventory; its first Fly is its launch
    CarriedBy(RoleId),                   // packed aboard another role before that role launches
    Parked,                              // a spacecraft already out there, picked when the plan is launched
}

pub enum Step {
    Fly     { who: RoleId, to: LocationId },      // lands or lifts off as the route needs
    Release { carrier: RoleId, who: RoleId },     // split
    Dock    { who: RoleId, onto: RoleId },        // join; `who` goes aboard `onto`
    Wait    { days: u32 },
    Load    { who: RoleId, kind: CargoKind, kg: f64 },
    Transfer { kind: CargoKind, from: RoleId, to: RoleId },
    Deliver { who: RoleId, contract: ContractSlot },
    Abandon { who: RoleId },                      // left where it is, out of the mission
}
```

Apollo, written out:

```
roles  Saturn (launched) · CSM (on Saturn) · LEM (on CSM)
 1  Fly      Saturn → LEO
 2  Release  Saturn lets go CSM          Saturn abandoned
 3  Fly      CSM → lunar orbit
 4  Release  CSM lets go LEM
 5  Fly      LEM → lunar surface
 6  Load     LEM  regolith 100 kg
 7  Fly      LEM → lunar orbit
 8  Dock     LEM onto CSM
 9  Transfer regolith LEM → CSM
10  Release  CSM lets go LEM             LEM abandoned
11  Fly      CSM → Earth surface
12  Deliver  CSM  contract
```

Two launches, a transfer stage sent up first and the ship after it:

```
roles  Tug (on pad) · Ship (on pad)
 1  Fly      Tug → LEO
 2  Fly      Ship → LEO                  the second launch
 3  Dock     Ship onto Tug
 4  Fly      Tug → Mars orbit
 5  Release  Tug lets go Ship
 6  Fly      Ship → Mars surface
```

Make the Tug `Parked` and the same script is the reusable tug: step 1
goes, and launching the plan asks which parked spacecraft plays it.

The steps run **in order, one at a time**: while the LEM is down, the
CSM is simply parked, paying its power and endurance flaws as any
parked spacecraft does. Two parts moving at once is left for later; no
case in §3 needs it.

A plan lives on the company (`mission_plans`), named, and is a
template: roles name designs, not units. Launching it takes a unit of
each role's design from inventory (or the parked spacecraft chosen for
a `Parked` role) and holds them for the run. Copy and edit for a
similar mission.

### 7.2 Checking it before launch

A dry run of the script over masses, with no dice: for each step, who
is aboard whom, the driver's delta-v needed against available with
that load, whether the stack stays powered (`trip_power_along`), and
the EDL verdict for a landing. Shown as the script with a margin
column; the first step that does not close is named, and the plan does
not launch with one. This is the planning tool: the same view answers
"how much regolith can the LEM bring up".

It reuses the per-leg capability code; what is new is carrying the
state (propellant left, what is aboard) from one step into the next.

### 7.3 Running it

A `MissionRun { plan, cursor, bindings: role → flight | spacecraft |
aboard(role) }` on the game state. Each step is one of the operations
that already exist — `launch_rocket`, `fly_spacecraft`,
`undock_payload`, `dock_spacecraft` — or one of the new cargo ones;
the run issues the step, waits for it to finish (the flight arrives),
and moves on. The daily tick advances runs after flights.

Two gaps from §7.0 close here: the launch packs roles to any depth,
and a release happens wherever the script says, not only at the end of
the carrier's flight.

**When it goes wrong.** A role lost, or a step that can no longer
close (a flaw cost the delta-v): the run stops, the game pauses with a
report, and every surviving vehicle is where it is, in the fleet, for
the player to fly by hand; units still on the ground go back to
inventory. No automatic replanning, no fallbacks in the script. A pad
abort is the exception: the run waits out the stand-down and launches
again.

### 7.4 Where the player meets it

A Missions tab of its own: the saved plans; an editor that is the
script listing above with the margin column beside it; launch; and the
runs in progress with their cursor. Single-vehicle launches stay on
the Launches tab as they are.

The Δv planner moves here and is absorbed. Today it is a modal off
Launches: pick a design or a spacecraft, a payload and a start, then
add legs and payload drops and watch the delta-v left. That is the
editor with one role. So the planner key opens the editor on an
unsaved one-role plan, and saving it is optional; `DvPlannerState`,
`PlanAction` and the two planner modals go once the editor covers
them.

### 7.5 The docking port and the rendezvous flaw (Q4, Q10)

`Stage.docking_port: Option<DockingPort>`, a fitting like legs with a
fixed mass from balance, set in the designer. A `Dock` needs one on
each side; the dry run says so when it is missing. A role that rides
up stacked and is only ever released needs none.

A `Rendezvous` phase in the rocket flaw pool, generated only for a
design with a port and rolled for the vehicle that docks (`who`), at
the `Dock` step. Its one consequence is new and mild:
extra delta-v spent on the approach (a few tens of m/s of the docking
vehicle's propellant), never a loss. Found and revised like any flaw.
Words: "approach radar drops lock, a second pass", "thruster plume
pushes the target off".

### 7.6 Tagged cargo (Q5)

```rust
Payload::Cargo { kind: CargoKind, mass_kg: f64, origin: LocationId, contract: Option<ContractId> }
```

`CargoKind` is data (regolith, asteroid sample, …), and a location
lists the kinds it offers. `Load` is instant and free; the limit is
what the vehicle can then lift. A contract can ask for *N kg of kind K
from origin O at destination D*, which is the sample return; the
outbound `ContractDelivery` stays as it is. The depot loop later holds
the same thing.

### 7.7 Steps

1. **The script and the dry run.** `MissionPlan`, `Role` with all
   three starts, `Step` (flight steps only: Fly, Release, Dock, Wait,
   Abandon), validation, the step-by-step feasibility as a pure
   function; tests with margins for the Apollo shape and the
   two-launch shape. No behaviour change; oracle identical.
2. **The run.** `MissionRun`, nested packing to any depth, release at
   any stop, launches at any step, the daily advance, the
   stop-and-report, the pad-abort wait. Tests fly both shapes to the
   end and through a mid-mission loss. Oracle identical (bots fly no
   scripts).
3. **The Missions tab.** Plans, editor with margins, launch, runs; the
   Δv planner folded in and its modals removed.
4. **The docking port and the rendezvous flaw.** The fitting, the
   designer control, the dry-run check, the flaw; the manual dock needs a port too. A
   save migration fits a 0 kg port to everything already in space
   (Q14); designs and inventory default to none.
5. **Tagged cargo.** `Payload::Cargo`, Load / Transfer / Deliver, the
   contract kind, Asteroid Prospecting's sample return restored.
6. **A bot and bands; file.**

## 8. Questions on §7

7. **One step at a time** (§7.1): everything not named by the current
   step waits. Good enough for a first pass?
   USER:  Yes
   CLAUDE: Kept.

8. **Where roles start.** Everything on one launch (as drafted), or
   also a role that is *launched on its own* in a later step, or one
   that is *a spacecraft already parked* somewhere (the reusable tug)?
   The second and third make two-launch missions; I would add "already
   parked" in step 2 and leave multi-launch for after.
   USER:  I think it would probably be good to include multiple launches from
   the getgo.
   CLAUDE: In from step 1. It costs little in the model: a role that
   starts on the pad is launched by its own first `Fly`, whenever the
   script reaches it, so two such roles are two launches (§7.1, and the
   second example there). "Already parked" is in too. What it does
   raise is when the units are taken (Q13).

9. **When it goes wrong** (§7.3): stop, pause, hand the pieces to the
   player. Or should a script be able to carry a fallback (e.g. "if
   the lander is lost, CSM flies home")?
   USER:  Hand it back.
   CLAUDE: As §7.3. One softening: a pad abort is not a failure, the
   run waits out the stand-down and tries the launch again.

10. **Does docking need hardware?** A docking port as a fitting on a
    stage (small mass, like legs) would make "can this dock" a design
    choice and decide which designs draw the rendezvous flaw. Without
    it every rocket can dock and every rocket's pool gets the words.
    USER:  Yes, that's a good idea.
    CLAUDE: §7.5: `Stage.docking_port`, a fixed mass from balance,
    wanted on both sides of a `Dock`. Riding up stacked and being
    released needs none, as now. It also lands on the manual dock
    action that exists today (Q14).

11. **Loading cargo:** instant and free at a location that offers the
    kind, or time per ton? And is what a location offers fixed data,
    or something a contract defines?
    USER:  At our 1 day granularity I think instant and free is the right way
    to go.
    CLAUDE: Done that way. For the half you did not answer I have taken
    fixed data: a location lists the kinds it offers, a contract names
    one of them.

12. **A Missions tab of its own** (§7.4), or inside Launches?
    USER:  It's own tab but maybe we want to pull Plan from Launches in here?
    CLAUDE: Yes, and I think it goes further than moving it: the Δv
    planner *is* a one-role script (legs and "drop payload", margins as
    you go, from a design or a parked spacecraft). The Missions editor
    does all of that and can save the result, so I would have it
    replace the planner rather than sit beside it (§7.4, Q15).

## 9. Questions on the answers

13. **When are the units taken?** With several launches, either every
    role's unit must be in inventory when the plan is launched and is
    held for the run (simple, and the dry run is then about real
    hardware), or each is taken at its own launch step and the run
    waits if it is not built yet (lets you start before the second
    rocket is finished, but a run can then sit waiting forever). I
    would hold them all at the start.
    USER:  Yes, requre sufficient inventory to start a mission.  If we want
    projects that have multiple builds we can add a new abstraction above
    missions later.
    CLAUDE: Held at the start, then. §7.1 already says so.

14. **Ports and the manual dock.** Once the port exists, should the
    by-hand dock on the Launches tab need it too? I think it must, or
    the fitting is optional in practice. Spacecraft already flying in
    old saves would then be unable to dock; I would accept that
    rather than grandfather them.
    USER:  Would it be feasible to give old save ships a zero mass dock apratus?
    CLAUDE: Yes, cheaply. `DockingPort { mass_kg }` carries its own
    mass, as `Legs` does, so the save migration that arrives with the
    port (step 4) fits one at 0 kg to the top stage of every spacecraft
    and flight already off the ground. Designs and units still in
    inventory get none: those can be revised to fit a real one. The
    manual dock then needs a port like the script does.

15. **Replace the Δv planner** with the one-role editor (§7.4), rather
    than keep both?
    USER:  Yes
    CLAUDE: Replaced, in step 3.

## 10. Record

**Step 1 (the script and the dry run).** `src/mission.rs`:
`MissionScript` (not `MissionPlan`: `path_planning` already has an
enum of that name for one route's verdict), `Role`, `RoleStart`,
`Step`, `validate`, and `dry_run(script, vehicles, pad, bal)`, which
returns a `StepReport` per step (days, delta-v needed and left, load,
landing and entry verdicts) up to the first that does not close.
`rocket_perf::fly_route_powered` is `trip_power_along`'s body taking a
vehicle as it stands, so the dry run burns and ticks power with the
flights' own code. Vehicles that wait run the parked power tick.
Not judged yet: power of a vehicle while it is aboard another (the
game does not tick it either).

Found on the way, for step 2: `fly_spacecraft` plans its path on the
design with full tanks (`shortest_path_for_rocket`) and only builds
the route on the real vehicle, so a part-spent spacecraft can be sent
on a route it cannot finish. The dry run plans on the vehicle's state
(`shortest_path_for_rocket_state`); the run should make the two agree.

**Step 2 (the run).** `MissionRun` (in `mission.rs`) on
`GameState.mission_runs`, driven by `game_state/mission_ops.rs`:
`start_mission(script, parked)` refuses a script that is malformed,
short of hardware or that does not close in the dry run with the
hardware at hand, then takes the units and issues the first step;
`advance_missions` runs in the daily tick after the parked-spacecraft
tick. Decisions made on the way:

- **Held units leave inventory.** The run owns them
  (`Bound::Held(unit)`) until they launch, so nothing else can fly,
  pack or retrofit them, and no inventory reader needed a new check.
  They go back on the shelf if the run stops.
- **A role is its `RocketId`.** A vehicle keeps that id as a flight, a
  parked spacecraft and a payload, so the run stores only the id and
  looks up where it is; there is no second record of location to
  drift.
- **Carried roles ride with `deploy_at: None`** and are let go by the
  script's `Release` (the existing undock), so arrival needed no
  change to release at any stop. Packing is to any depth.
- **Timing.** A step is issued the day after the one before it
  finishes, so a run takes up to a day longer per flight than the dry
  run says.
- **`fly_spacecraft` now plans on the vehicle as it stands** (the
  finding above). One old test sent a craft to GEO on a stage that
  could not get there and relied on it stranding; it now checks the
  refusal and flies to GTO.
- A launch failure destroys what is aboard, as it does for a manual
  manifest. A pad abort returns the carrier to being held, grounded,
  and the carried units never left.

Found on the way, not fixed: on the **manual** launch screen a pad
abort drops the spacecraft packed as payloads (`build_launch_payloads`
has already taken them from inventory and the scrub path lets the
manifest go). The script path does not have this. Fixed since (e5dddfe).

**Step 3 (the Missions tab)** became 28.1
(`28_1_MISSIONS_TAB.md`), and **steps 4 to 6** became 28.2
(`28_2_DOCKING_AND_CARGO.md`), which also removed the Δv planner. All
done. There is no bot that flies missions and no band for them (28.2 Q8).
Hand-over (§2, §3b) was left for later and is in ROADMAP.md.
