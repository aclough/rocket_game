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
   USER:

2. **Hand-over without a split:** when the lander takes over, does the
   nesting literally invert (the lander's record now carries the tug),
   or does the assembly become a flat list of members with a driver
   mark? The flat list is the bigger data change and reads simpler.
   USER:

3. **Who decides the driver** (§2): authored, solved, or proposed and
   overridable? And is a mission scripted in full before launch, or
   step by step as today's fly-again-from-the-fleet?
   USER:

4. **Join inside a mission** needs two branches on one calendar and
   one waiting for the other. Is a rendezvous free and certain once
   both are at the location, or does it cost time, delta-v or risk?
   USER:

5. **Cargo that originates somewhere** (a sample): just mass with a
   contract id that appears on landing, or something with more to it?
   USER:

6. **First slice.** The smallest thing worth playing: I'd guess the
   hand-over alone (ion cruise, hypergolic landing) on today's
   step-by-step missions, then split-and-rejoin, then the sample
   contract. Or lead with the contract?
   USER:
