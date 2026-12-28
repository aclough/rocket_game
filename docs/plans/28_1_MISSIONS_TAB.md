# 28.1 The Missions tab

Step 3 of `28_NONLINEAR_STAGING.md`: where the player writes, checks,
launches and watches mission scripts. Steps 1 and 2 are in: the script,
its dry run, and the run that flies it. Nothing on screen reaches them
yet.

## 1. Where scripts live

`Company.mission_scripts: Vec<MissionScript>` (`#[serde(default)]`),
beside the rocket projects they name. A script is a template; a run
takes its own copy at launch (already so in step 2), so editing or
deleting a saved script never touches a mission in flight.

## 2. Where it shows (Q1)

Writing and flying are two places: scripts on a tab of their own,
missions in flight on Launches. This replaces the single tab of
`28_NONLINEAR_STAGING.md` §7.4.

### 2.1 The Missions tab: scripts

A new `Tab::Missions` after Launches. The list of scripts, with the
usual detail pane on the right:

```
┌ Missions ──────────────┬───────────────────────────────────────────────────┐
│ > Lunar landing        │ Lunar landing              11 days · closes       │
│   Tug and ship         │ roles  Saturn (Saturn V, on pad)                  │
│   Comsat by tug        │        CSM    (CSM, on Saturn)                    │
│                        │        LEM    (LEM, on CSM)                       │
│                        │                                    Δv left  days  │
│                        │  1 Fly      Saturn → LEO              462     0   │
│                        │  2 Release  Saturn lets go CSM                    │
│                        │  3 Abandon  Saturn                                │
│                        │  4 Fly      CSM → Lunar Orbit         614     4   │
│                        │  …                                                │
│                        │ Hardware: Saturn V 1/1 · CSM 1/1 · LEM 0/1        │
└────────────────────────┴───────────────────────────────────────────────────┘
 [N] New  [Enter] Edit  [L] Launch  [C] Copy  [X] Delete  [?] Keys
```

The roles, the listing with the dry run's margin column (against a
fresh unit of each design), the first step that does not close in red
with its reason, and a hardware line: units on the shelf against units
needed, per design. A design not finished yet says so there.

### 2.2 The Launches tab: missions in flight

A "Missions" section above "In Flight", one line per run:

```
  ── Missions ──
  ▶ Lunar landing   step 5/12  Fly LEM → Lunar Surface
    Tug again       stopped at step 3: Tug was lost
```

`Enter` opens the listing with a cursor on the step in hand and the
steps done dimmed. `[X]` clears a finished or stopped run. The flights
and spacecraft a run is using stay in their own sections, marked with
its name.

- The Launches cursor covers only the ready rockets today, so it has
  to learn to move over the mission lines too.
- The by-hand `[F]ly`, `[D]ock` and `[U]ndock` do not know about runs.
  They will refuse a spacecraft on a running mission. The check goes in
  the UI, since the run itself uses the same operations.

## 3. The editor

Full screen, like the rocket designer, because the listing wants the
width. Left: roles and contract slots (§5). Right: steps with the live
margin column; the dry run is re-run on every edit (it is
microseconds).

**Roles pane.** `A` add a role: pick a design (any not retired, built
or not) or `N` for a new one (§4), then how it starts: on the
pad, aboard another role (pick which), or parked. `X` removes a role
that no step names. `R` renames (default name: the design's, with a
number if it repeats). `E` edits the role's design
while it is a draft, and `G` sends that draft to be researched (§4).

**Steps pane.** `A` adds a step after the selected one, by verb:

| Key | Step | Then pick |
|-----|------|-----------|
| `F` | Fly | who (roles free at that point), then where: the destinations that vehicle can reach *from the state the dry run has it in at that line*, cheapest first, with the Δv each costs |
| `R` | Release | carrier, then one of what is aboard it at that line |
| `D` | Dock | who, then onto whom (those in the same place at that line) |
| `W` | Wait | days |
| `B` | Abandon | who |
| `V` | Deliver | a contract slot whose cargo is aboard a free vehicle at that line (§5) |

So the editor only offers what is possible at that point in the
script, which is the Δv planner's "reachable from here" list
generalised to several vehicles. `X` deletes a step, `[`/`]` move it
up or down. A script that no longer closes after an edit is allowed
(you are in the middle of writing it); it just cannot be launched.

**Parked roles while planning.** A template does not name a
spacecraft. For the margin column the editor needs one, so a parked
role carries a *planning assumption*: either "a fresh unit at
location X" (default, picked when the role is added) or a particular
spacecraft in the fleet, as it stands. This lives in the editor's
state, not the script.

`Esc` leaves, saving the script (a new script that is still empty is
dropped).

## 4. Designing inside a mission (Q3)

The model is an engine sketched inside the rocket designer: it starts
as a `Proposed` project with real numbers, hidden from the panes, and
starts costing work only when the rocket is committed. A role's rocket
gets the same treatment. `DesignStatus::Proposed` exists for rockets
already, noted as "the hook if rocket drafts ever work like engine
drafts", and has never been used.

**Every role always has numbers.** A role names a rocket project, and a
draft is a project, so the dry run needs no special case for a design
that is unfinished or only sketched.

**The loop.** Picking a design for a role offers `N`, a new one: the
rocket designer opens blank, and `[D]` there saves a `Proposed` draft
that the role uses. Look at what it does to the mission, press `E` on
the role to open it again with every edit allowed, and repeat. No work
has been done on a draft, so changing it costs nothing, rolls no flaws
and needs no variant.

**Sending it to be researched** is `G` on a role, one design at a time
(Q7). The draft becomes an ordinary project in design, appears on the
Rockets tab, and takes the draft engines it uses with it, as committing
a rocket does today. It is the same project, so the role still points at
it. From then on it is read-only from the mission: `[M]odify` and
`[V]ariant` on the Rockets tab are how it changes, with what those cost.

**The mission stays in view.** Opened from a role, the designer gets a
strip with the script's steps and their Δv left, re-run on every
keystroke with the stages as they stand on screen, and the change
against the draft as it was when you opened it:

```
┌ Lunar landing: LEM ─────────────────────────────────────────────┐
│ 1 Saturn → LEO  462 (-38) · 4 CSM → Lunar Orbit  614 (-51)      │
│ 5 LEM → Surface  210 (+160) · 7 LEM → Lunar Orbit  95 (+88)     │
└─────────────────────────────────────────────────────────────────┘
```

So a heavier LEM shows what it costs the Saturn at once. Its payload
figure starts at what the role really carries.

**`Esc` in the designer** drops the edits since it was opened; a draft
that was never saved goes with them.

**Keeping drafts.** They live with the saved script, so a half-planned
mission can be left and come back to:

- Loading a save sweeps away `Proposed` engines and reactors as
  leftovers of an interrupted designer. It must keep those a rocket
  draft uses, and drop rocket drafts no script names.
- Deleting a script, or removing a role, deletes a draft nothing else
  uses. Drafts and scripts may share: a copied script uses the same
  draft until one of them picks another.

## 5. Contracts (Q5)

### 5.1 The slot

A script is reused and a contract is not, so the script holds a slot
and the launch fills it, as with a parked spacecraft:

```rust
pub struct ContractSlot {
    pub name: String,        // "Payload"
    pub aboard: RoleId,      // the role it starts aboard
    pub planning_kg: f64,    // what the margins assume while writing: typed,
                             // or filled in from an accepted contract
}
// MissionScript.contracts: Vec<ContractSlot>      (#[serde(default)])
Step::Deliver { slot: ContractSlotId }
```

The cargo stays with the role it starts on (moving it is step 5's
`Transfer`). The dry run counts `planning_kg` in the load until
`Deliver`; at launch it is run again with the real contract's mass, and
also checks that `Deliver` happens at the contract's destination and
that the mission's days fit its deadline.

Tug and comsat, written out:

```
roles  Booster (on pad) · Tug (on Booster)      slot  Payload, on Tug
 1  Fly      Booster → LEO
 2  Release  Booster lets go Tug
 3  Abandon  Booster
 4  Fly      Tug → GEO
 5  Deliver  Payload
 6  Fly      Tug → LEO                          ready for the next one
```

Contracts with an itinerary (go somewhere and come back) are left out
of slots for now; they fly from the Launches tab as today.

### 5.2 What the game has to change

- **Arrival pays out whatever is aboard, wherever it is.** That works
  because a manual launch always goes to the contract's destination. A
  mission stops on the way. New rule: a contract on a running mission is
  settled only by its `Deliver`; any other is settled on arrival at its
  own destination, and otherwise stays aboard. So after a stopped
  mission you can fly the cargo on by hand and still be paid.
- **One settlement.** Payment, reputation and removing the contract
  move into one function that arrival and `Deliver` both call.
- **Loss at any depth.** The failure paths look only at the top level
  of the manifest. A contract inside a carried vehicle, or on a parked
  one that is lost, must count as lost too (what that costs is in §10).
- **Promised once.** A contract on a running mission is not offered by
  the manual launch, and counts as flying in `player_accepted_unflown`,
  including while its vehicle is parked.
- **Payload flaws.** The deploy flaws that can lose a payload roll at
  `Deliver` for a mission's contract, not at every stop.
- **A partial failure** means the vehicle came up slightly short of
  where it was going (95–100% of the Δv needed), or landed hard. In a
  mission the last flight to bring the cargo to its destination decides
  the pay (Q9): full if it got there properly, the usual
  `partial_payment_fraction` if that flight was a partial. A booster
  that falls a little short does not cut the pay when the tug it
  carried then makes the destination. Cargo delivered anywhere else
  earns nothing. Manual launches are unchanged.
- **Remembering the partial.** `Flight.launch_partial` is dropped when a
  flight becomes a parked spacecraft, and `Deliver` comes after that, so
  the run has to keep it for the cargo until it is delivered or flown on.

## 6. Launching

`L` on a script. Each parked role asks for a spacecraft (the ones of
that design, with where they are) and each slot for an accepted
contract (with destination, mass and deadline). A slot may be left
empty and then flies with nothing in it. Then `start_mission`: its
refusal ("no LEM in inventory for LEM", "step 8: LEM cannot reach Lunar
Orbit …") is the status line. On success the game switches to Launches
with the cursor on the new run.

## 7. The rest

**The Δv planner** stays on Launches until step 5 of plan 28 (Q4).

**Help and tests:** help modal and footer hints for the tab, the editor
and the Launches additions (`keys.rs`); render smoke for an empty tab, a
script that closes, one that does not, the editor, the designer with
its mission strip, and Launches with a run going and one stopped.

**The onboarding guide** is not touched: missions are well past it.

### Steps

1. **Contracts in scripts.** The slot, `Deliver`, the dry run, the
   settlement changes of §5.2; tests fly the tug and comsat to payment
   and through a loss. No screen yet.
2. **The two tabs.** `Company.mission_scripts`, the Missions tab
   (read-only), launching with its picks, missions on Launches. Scripts
   can only come from tests at this point.
3. **The editor.** Roles, slots, steps, the offered choices, live
   margins, over designs that already exist.
4. **Designing inside a mission.** Drafts from a role, the mission
   strip, sending a draft to be researched, keeping drafts in saves.

Help, hints and render smoke go in with each. One commit each.

## 8. Questions

1. **Layout** (§2): scripts and runs as two lists in one tab, or runs
   on the Launches tab beside the flights they are made of?
   USER:  I sort of think that Scripts should be its own mission/planning tab
   and the Launches tab should include missions in fight.
   CLAUDE: Split that way, §2.1 and §2.2.

2. **Editor full screen** (§3), like the designer?
   USER:  Yes
   CLAUDE: Kept.

3. **Unbuilt designs in a script** (§3): allowed while writing, as the
   planner allows today? Launch needs the units either way.
   USER:  I think the analogy here is undesigned engines in a rocket designer.
   We want to be evaluating the delta-v of every step while designing missions
   which means having a notion of the mass, propulsion, etc, of every design for
   the UI while we're making them.  It would be good to do a design in the
   context of a mission, though, so that we can tweak it and see how our changes
   affect the overall mission iteratively.
   CLAUDE: §4. A role's rocket can be a draft, as an engine can in the
   rocket designer, and the designer opened from a role shows the whole
   mission's margins as you edit. It is the largest piece here, so it is
   a step of its own. Questions 6 and 7 come out of it.
   USER:  Good call splitting that out.

4. **The planner** (§7): keep it until step 5 (my preference), or
   bring a ballast forward so it can go now?
   USER:  We can hold off until step 5
   CLAUDE: It stays until then.

5. **Contracts.** Until step 5 a script cannot carry a customer's
   payload, so missions earn nothing yet. Is that acceptable for two
   steps, or should `Deliver` of an ordinary contract payload (a role
   starts with it aboard, a step hands it over at a destination) come
   forward into this one? It is small, and it would let a script fly
   today's contracts with a tug.
   USER:  That would be useful, lets bring it forward.
   CLAUDE: §5, as the first step. It is less small than I said: arrival
   pays out any contract aboard wherever the vehicle stops, so the
   settlement has to change (§5.2).

## 9. Questions on the answers

6. **Changing an existing design from a mission:** modify the project,
   or make a variant? I would offer both, with the keys and limits they
   have on the Rockets tab (§4), rather than have the game choose.
   USER:  The idea is that the user can start creating an entirely new rocket
   design from within the context of the mission, go and see how the design
   affects the mission, and then alter the design.  Since the work on the design
   hasn't been done yet none of the implications of a modification or varient
   really apply yet since the design isn't even in "In Design" yet.
   CLAUDE: Then a mission only ever edits drafts, freely, and I have
   dropped modify and variant from it. A design already being worked on
   is changed on the Rockets tab. §4 rewritten.

7. **When does a draft rocket start costing design work?** Either it
   stays a free sketch with the saved script until you press `[G]`, so
   you can leave a mission half planned and come back; or saving the
   script starts work on its drafts, which is closer to how committing a
   rocket starts its engines. I prefer the first.
   USER:  Yes, we need a specific command to take the design from within the
   mission and move it to the Rocket tab to be researched.  Ideally this could
   be done on a per-design basis.
   CLAUDE: `G` on a role, one design at a time (§4).

8. **The planning mass of a contract slot** (§5.1): a number you type,
   replaced by the real mass at launch? I would also let you fill it in
   from a contract on the books.
   USER:  That sounds good.
   CLAUDE: Both ways, §5.1.

9. **A partial launch failure in a mission** (§5.2): full pay if the
   cargo arrives, or the same reduced fraction as a manual launch?
   USER:  Full pay only at the destination I think.  Too much incentive to
   cheese otherwise.
   CLAUDE: Agreed after talking it through: the last flight to bring the
   cargo to its destination decides the pay, full if it got there
   properly and the usual fraction if it was a partial. A one-rocket
   script then pays the same as the manual launch (§5.2).

## 10. Record

**Step 1 (contracts in scripts).** `ContractSlot` on `MissionScript`,
`Step::Deliver`, `SlotRun { contract, partial }` on `MissionRun`;
`dry_run` takes the cargo in each slot and `start_mission` the contract
picked for each. `settle_contract` is the one place a delivery is paid
for. Decided on the way:

- **Where cargo starts.** A slot must be on a role that starts on the
  ground, directly or aboard another. A parked tug collects cargo by
  having the vehicle that brought it up dock.
- **Refused at launch:** a contract no step delivers, one the script
  cannot deliver by its deadline, one already on its way, and a
  there-and-back one.
- **When a mission ends early** with the cargo already where it is
  wanted, it is settled then. It would otherwise have to fly away and
  come back to count as arriving.
- **The deploy flaw** rolls at `Deliver` and adds to the flight's open
  review. A review of its own would replace the flight's.
- **A manual launch refuses a contract that is already on its way**,
  whether on a mission or an ordinary flight. It used to let the same
  contract be flown twice, and the second flight earned nothing.
- **Losing cargo after launch** keeps today's rule, now at any depth and
  for parked vehicles: the reputation of a lost payload, with the
  contract left open until its deadline. Only a launch failure forfeits
  it on the spot.

**Step 2 (the two tabs).** `Company.mission_scripts`; the Missions tab
(`ui/missions.rs`, `ui/draw/missions.rs`) with `[L]`, `[C]` and `[X]`;
missions on Launches, on the same cursor after the ready rockets.
`check_mission` is `start_mission` without the launch, so the launch
dialog shows live whether the picks can fly, by the rule that will
launch them. Decided on the way:

- **One dialog for all the picks**, opened even when there are none, so
  a stray `[L]` does not launch anything. A refusal is shown on it
  rather than on the status line.
- **Slots start empty**; `[←→]` steps through the contracts.
- **A parked role is planned with** the first free spacecraft of its
  design, and shows no margins when there is none. The editor adds "a
  fresh unit at X" (§3).
- **Deleting a script asks first**, as retiring a design does.
- **A mission's details** also say where each vehicle is and which
  contract is aboard.
- **A long listing scrolls** with PgUp and PgDn.
- `[N]` and `[Enter]` (edit) come with the editor.

**Step 3 (the editor).** `ui/script_editor.rs`, with `[N]` and `[Enter]`
on the Missions tab. What a step is offered comes from `stand_after`,
the dry run stopped at that line, so the lists and the margins are the
same calculation. Different from §3, or decided on the way:

- **Places out of reach are listed too**, last and marked, not left
  out. A step that does not close can be put in, and the steps after it
  take the vehicle to be where it was sent; §4 needs that, to write the
  mission first and make the design fit it.
- **A parked role is first planned with** a free spacecraft of its
  design if there is one, as the Missions tab does, and otherwise a
  fresh one in LEO. `[P]` changes it. It is not saved with the script.
- **`[S]` changes how a role starts, and `[Enter]` its design** (or a
  slot's planning mass), so a role need not be removed to be changed.
- **`[N]` names the mission.** Two scripts, or two roles in one, cannot
  share a name.
- **`Esc` always saves.** There is no way yet to leave without saving;
  `[C]opy` first to try something.
- `[N]`ew design, `[E]` and `[G]` in the roles pane come with step 4.

**Step 4 (designing inside a mission).** `ui/draft.rs` is the designer
opened from a role; `Company::{save_rocket_draft, start_draft,
sweep_drafts}` are a draft's life. Decided on the way:

- **Planning goes on past a flight that falls short** (`planning_run`),
  on the Missions tab, in the editor and in the designer's strip. It
  used to stop there, so a Saturn a little too small hid what the lander
  had left. The vehicle that fell short shows `?` on its later flights.
  Launching still needs every step to close.
- **The strip** drops the flights a design has no part in when it would
  take more than four lines.
- **The designer starts from the role's first flight**: its payload, and
  where from and to, so a landing burn is drawn for the right body.
- **`Esc` also restores draft engines** changed since the designer was
  opened. One already in design is changed for good, as it is from the
  Rockets tab.
- **A shared draft engine** changes in every draft that uses it, and is
  offered only to a mission's drafts, not to a rocket designed on the
  Rockets tab, which would wait on it forever.
- **Drafts win no bids.** The rule that lets a design bid only ruled out
  ones in design.
- **Unused drafts are swept** when the editor is left, a script is
  deleted or a save is loaded, not when the role is removed, so a draft
  can be picked again until then.
- Draft reactors are still dropped on load: only a tested reactor can go
  in a rocket, so no draft uses one.
