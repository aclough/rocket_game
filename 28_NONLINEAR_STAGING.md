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
    Launched,                            // flies itself off the pad
    CarriedBy(RoleId),                   // aboard another role at the start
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

The steps run **in order, one at a time**: while the LEM is down, the
CSM is simply parked, paying its power and endurance flaws as any
parked spacecraft does. Two parts moving at once is left for later; no
case in §3 needs it.

A plan lives on the company (`mission_plans`), named, and is a
template: roles name designs, not units. Launching it takes a unit of
each role's design from inventory. Copy and edit for a similar mission.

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
the player to fly by hand. No automatic replanning.

### 7.4 Where the player meets it

A Missions screen: the saved plans; an editor that is the script
listing above with the margin column beside it; launch; and the runs
in progress with their cursor. Single-vehicle launches stay on the
Launches tab as they are.

### 7.5 The rendezvous flaw (Q4)

A `Rendezvous` phase in the rocket flaw pool, rolled for the vehicle
that docks, at the `Dock` step. Its one consequence is new and mild:
extra delta-v spent on the approach (a few tens of m/s of the docking
vehicle's propellant), never a loss. Found and revised like any flaw.
Words: "approach radar drops lock, a second pass", "thruster plume
pushes the target off".

### 7.6 Tagged cargo (Q5)

```rust
Payload::Cargo { kind: CargoKind, mass_kg: f64, origin: LocationId, contract: Option<ContractId> }
```

`CargoKind` is data (regolith, asteroid sample, …), and a location
says what can be loaded there. A contract can ask for *N kg of kind K
from origin O at destination D*, which is the sample return; the
outbound `ContractDelivery` stays as it is. The depot loop later holds
the same thing.

### 7.7 Steps

1. **The script and the dry run.** `MissionPlan`, `Role`, `Step`
   (flight steps only: Fly, Release, Dock, Wait, Abandon), validation,
   the step-by-step feasibility as a pure function; an Apollo-shaped
   test with its margins. No behaviour change; oracle identical.
2. **The run.** `MissionRun`, nested packing to any depth, release at
   any stop, the daily advance, the stop-and-report. Tests fly the
   Apollo shape to the end and through a mid-mission loss. Oracle
   identical (bots fly no scripts).
3. **The Missions screen.** Plans, editor with margins, launch, runs.
4. **The rendezvous flaw.**
5. **Tagged cargo.** `Payload::Cargo`, Load / Transfer / Deliver, the
   contract kind, Asteroid Prospecting's sample return restored.
6. **A bot and bands; file.**

## 8. Questions on §7

7. **One step at a time** (§7.1): everything not named by the current
   step waits. Good enough for a first pass?
   USER:

8. **Where roles start.** Everything on one launch (as drafted), or
   also a role that is *launched on its own* in a later step, or one
   that is *a spacecraft already parked* somewhere (the reusable tug)?
   The second and third make two-launch missions; I would add "already
   parked" in step 2 and leave multi-launch for after.
   USER:

9. **When it goes wrong** (§7.3): stop, pause, hand the pieces to the
   player. Or should a script be able to carry a fallback (e.g. "if
   the lander is lost, CSM flies home")?
   USER:

10. **Does docking need hardware?** A docking port as a fitting on a
    stage (small mass, like legs) would make "can this dock" a design
    choice and decide which designs draw the rendezvous flaw. Without
    it every rocket can dock and every rocket's pool gets the words.
    USER:

11. **Loading cargo:** instant and free at a location that offers the
    kind, or time per ton? And is what a location offers fixed data,
    or something a contract defines?
    USER:

12. **A Missions tab of its own** (§7.4), or inside Launches?
    USER:
