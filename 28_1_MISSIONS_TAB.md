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

## 2. The tab

A new `Tab::Missions` after Launches. Two lists, one above the other,
with the usual detail pane on the right:

```
┌ Missions ──────────────┬───────────────────────────────────────────────────┐
│ Scripts                │ Lunar landing              11 days · closes       │
│ > Lunar landing        │ roles  Saturn (Saturn V, on pad)                  │
│   Tug and ship         │        CSM    (CSM, on Saturn)                    │
│                        │        LEM    (LEM, on CSM)                       │
│ In flight              │                                    Δv left  days  │
│   Lunar landing  5/12  │  1 Fly      Saturn → LEO              462     0   │
│   Tug again  stopped   │  2 Release  Saturn lets go CSM                    │
│                        │  3 Abandon  Saturn                                │
│                        │  4 Fly      CSM → Lunar Orbit         614     4   │
│                        │  …                                                │
│                        │ Hardware: Saturn V 1/1 · CSM 1/1 · LEM 0/1        │
└────────────────────────┴───────────────────────────────────────────────────┘
 [N] New  [Enter] Edit  [L] Launch  [C] Copy  [X] Delete  [?] Keys
```

- **A script selected:** its roles, its listing with the dry run's
  margin column (run against a fresh unit of each design, as the
  designs are today), the first step that does not close in red with
  its reason, and a hardware line: units on the shelf against units
  needed, per design.
- **A run selected:** the same listing with a cursor on the step in
  hand, steps done dimmed, and for a stopped run the reason. `[X]`
  clears a finished or stopped run from the list.

Keys: `N` new, `Enter` edit, `C` copy (the "similar mission" case),
`X` delete, `L` launch.

## 3. The editor

Full screen, like the rocket designer, because the listing wants the
width. Left: roles. Right: steps with the live margin column; the dry
run is re-run on every edit (it is microseconds).

**Roles pane.** `A` add a role: pick a design (any not retired, built
or not, as the Δv planner allows today), then how it starts: on the
pad, aboard another role (pick which), or parked. `X` removes a role
that no step names. `R` renames (default name: the design's, with a
number if it repeats).

**Steps pane.** `A` adds a step after the selected one, by verb:

| Key | Step | Then pick |
|-----|------|-----------|
| `F` | Fly | who (roles free at that point), then where: the destinations that vehicle can reach *from the state the dry run has it in at that line*, cheapest first, with the Δv each costs |
| `R` | Release | carrier, then one of what is aboard it at that line |
| `D` | Dock | who, then onto whom (those in the same place at that line) |
| `W` | Wait | days |
| `B` | Abandon | who |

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

## 4. Launching

`L` on a script. Parked roles each ask for a spacecraft (the ones of
that design, with where they are). Then `start_mission`: its refusal
("no LEM in inventory for LEM", "step 8: LEM cannot reach Lunar
Orbit …") is the status line. On success the cursor moves to the new
run.

## 5. The Δv planner

The plan was for the editor to replace it here. Having built the dry
run, one thing the planner does is not in a script yet: an **abstract
payload** ("this design, 5 t aboard, dropped at GTO"). A script only
knows vehicles carrying vehicles until tagged cargo arrives in step 5,
where `Load`/`Deliver` give it exactly that.

So I would keep the planner where it is through this step and remove
it in step 5, when the editor can do everything it does. The
alternative is to pull a `Ballast { kg }` on roles forward into this
step and remove it again when cargo lands.

## 6. Also in this step

- Help modal and footer hints for the tab and the editor (`keys.rs`).
- Render smoke cases: empty tab, a script that closes, one that does
  not, a run, the editor.
- The onboarding guide is not touched: missions are well past it.

## 7. Steps

1. `Company.mission_scripts`; `Tab::Missions` with the two lists and
   the read-only detail pane; launch and clear. (Scripts can only come
   from tests at this point.)
2. The editor: roles, steps, the offered choices, the live margins.
3. Help, hints, render smoke.

One commit each.

## 8. Questions

1. **Layout** (§2): scripts and runs as two lists in one tab, or runs
   on the Launches tab beside the flights they are made of?
   USER:  I sort of think that Scripts should be its own mission/planning tab
   and the Launches tab should include missions in fight.

2. **Editor full screen** (§3), like the designer?
   USER:  Yes

3. **Unbuilt designs in a script** (§3): allowed while writing, as the
   planner allows today? Launch needs the units either way.
   USER:  I think the analogy here is undesigned engines in a rocket designer.
   We want to be evaluating the delta-v of every step while designing missions
   which means having a notion of the mass, propulsion, etc, of every design for
   the UI while we're making them.  It would be good to do a design in the
   context of a mission, though, so that we can tweak it and see how our changes
   affect the overall mission iteratively.

4. **The planner** (§5): keep it until step 5 (my preference), or
   bring a ballast forward so it can go now?
   USER:  We can hold off until step 5

5. **Contracts.** Until step 5 a script cannot carry a customer's
   payload, so missions earn nothing yet. Is that acceptable for two
   steps, or should `Deliver` of an ordinary contract payload (a role
   starts with it aboard, a step hands it over at a destination) come
   forward into this one? It is small, and it would let a script fly
   today's contracts with a tug.
   USER:  That would be useful, lets bring it forward.
