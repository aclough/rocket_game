//! R&D projects: starting engine, reactor and rocket projects, finding
//! them by id, and the kind-agnostic dispatch across the three lists.

use super::*;

impl Company {
    /// Start a new engine design project. Returns the event if successful.
    #[allow(clippy::too_many_arguments)] // constructor-style, callers read positionally with names at the call site
    pub fn start_engine_project(
        &mut self,
        name: String,
        cycle: EngineCycle,
        preset: PropellantPreset,
        scale: f64,
        technology_id: Option<crate::technology::TechnologyId>,
        balance_cfg: &BalanceConfig,
    ) -> Option<GameEvent> {
        let project_id = self.next_project_id.mint();
        let engine_id = self.next_engine_id.mint();

        // The family decides the technologies; `technology_id` adds one
        // beyond them (a tech the family does not imply, in tests).
        let mut project = EngineProject::new(
            project_id, engine_id, name.clone(),
            cycle, preset, scale, balance_cfg,
        )?;
        if let Some(id) = technology_id.filter(|id| !project.technology_ids.contains(id)) {
            project.technology_ids.push(id);
        }
        self.engine_projects.push(project);
        Some(GameEvent::project(crate::project::ProjectKind::Engine, name, ProjectEvent::DesignStarted))
    }

    /// Start a tentative engine design in `Proposed` status. Used by the
    /// rocket designer; the engine doesn't enter the regular project
    /// queue until the parent rocket is finalised. Returns the new
    /// project id on success.
    #[allow(clippy::too_many_arguments)] // constructor-style, callers read positionally with names at the call site
    pub fn start_proposed_engine_project(
        &mut self,
        name: String,
        cycle: EngineCycle,
        preset: PropellantPreset,
        scale: f64,
        technology_id: Option<crate::technology::TechnologyId>,
        balance_cfg: &BalanceConfig,
    ) -> Option<EngineProjectId> {
        let project_id = self.next_project_id.mint();
        let engine_id = self.next_engine_id.mint();

        let mut project = EngineProject::new_proposed(
            project_id, engine_id, name,
            cycle, preset, scale, balance_cfg,
        )?;
        if let Some(id) = technology_id.filter(|id| !project.technology_ids.contains(id)) {
            project.technology_ids.push(id);
        }
        self.engine_projects.push(project);
        Some(project_id)
    }

    /// Iterator over engine projects that should be visible in the
    /// engines pane — everything except `Proposed`, which belongs to an
    /// in-progress rocket designer session, and everything the player
    /// has retired.
    pub fn visible_engine_projects(&self) -> impl Iterator<Item = (usize, &EngineProject)> {
        self.engine_projects.iter()
            .enumerate()
            .filter(|(_, ep)| !matches!(ep.status, EngineDesignStatus::Proposed { .. }))
            .filter(|(_, ep)| !ep.retired)
    }

    /// Look up an engine project by id.
    pub fn find_engine_project(&self, id: EngineProjectId) -> Option<&EngineProject> {
        self.engine_projects.iter().find(|ep| ep.project_id == id)
    }

    /// Look up an engine project by id, mutably.
    pub fn find_engine_project_mut(&mut self, id: EngineProjectId) -> Option<&mut EngineProject> {
        self.engine_projects.iter_mut().find(|ep| ep.project_id == id)
    }

    /// Spawn a `Proposed` reactor project the editor can iterate on
    /// without committing the player to real work. Promoted to
    /// `InDesign` via `promote_proposed_reactor` when the player hits
    /// Done; deleted via `delete_proposed_reactor` on cancel.
    pub fn start_proposed_reactor(
        &mut self,
        name: String,
        scale: f64,
        enrichment: crate::reactor::EnrichmentLevel,
        balance_cfg: &BalanceConfig,
    ) -> crate::reactor_project::ReactorProjectId {
        let project_id = self.next_reactor_project_id.mint();
        let reactor_id = self.next_reactor_id.mint();
        let project = crate::reactor_project::ReactorProject::new_proposed(
            project_id, reactor_id, name, scale, enrichment, balance_cfg,
        );
        self.reactor_projects.push(project);
        project_id
    }

    pub fn find_reactor_project(
        &self,
        id: crate::reactor_project::ReactorProjectId,
    ) -> Option<&crate::reactor_project::ReactorProject> {
        self.reactor_projects.iter().find(|rp| rp.project_id == id)
    }

    pub fn find_reactor_project_mut(
        &mut self,
        id: crate::reactor_project::ReactorProjectId,
    ) -> Option<&mut crate::reactor_project::ReactorProject> {
        self.reactor_projects.iter_mut().find(|rp| rp.project_id == id)
    }

    /// Visible reactor projects (everything not Proposed and not
    /// retired). Mirrors `visible_engine_projects`.
    pub fn visible_reactor_projects(
        &self,
    ) -> impl Iterator<Item = (usize, &crate::reactor_project::ReactorProject)> {
        self.reactor_projects.iter().enumerate().filter(|(_, rp)|
            !matches!(rp.status, crate::reactor_project::ReactorDesignStatus::Proposed { .. })
                && !rp.retired
        )
    }

    /// Reactor projects that are usable in a rocket — anything past
    /// design, i.e. Testing or Revising. Discovered un-revised flaws
    /// don't block installation; they fly with the reactor.
    pub fn installable_reactor_projects(
        &self,
    ) -> impl Iterator<Item = &crate::reactor_project::ReactorProject> {
        self.reactor_projects.iter().filter(|rp| !rp.retired && matches!(
            rp.status,
            crate::reactor_project::ReactorDesignStatus::Testing { .. }
            | crate::reactor_project::ReactorDesignStatus::Revising { .. },
        ))
    }

    /// Start a new rocket design project. Returns the event if successful.
    /// The engines a design uses, as "Name Rev N" with a count each, in
    /// stage order: what the Rockets tab lists under a project.
    pub fn engine_usage(&self, design: &RocketDesign) -> Vec<(String, u32)> {
        let mut seen: Vec<(String, u32)> = Vec::new();
        for stage in design.stage_groups.iter().flatten() {
            let rev = self.engine_projects.iter()
                .find(|ep| ep.design.id == stage.engine.id)
                .map(|ep| ep.revision)
                .or_else(|| self.contracted_engines.iter()
                    .find(|ce| ce.design.id == stage.engine.id)
                    .map(|_| 0))
                .unwrap_or(0);
            let key = format!("{} Rev {}", stage.engine.name, rev);
            if let Some(entry) = seen.iter_mut().find(|(k, _)| k == &key) {
                entry.1 += stage.engine_count;
            } else {
                seen.push((key, stage.engine_count));
            }
        }
        seen
    }

    /// Start a rocket project for a design. The design's id is the
    /// project's id, minted here — callers hand over the name and the
    /// stages, not an identity.
    pub fn start_rocket_project(
        &mut self,
        name: String,
        stage_groups: Vec<Vec<crate::stage::Stage>>,
        balance_cfg: &BalanceConfig,
    ) -> Option<GameEvent> {
        let project_id = self.next_rocket_project_id.mint();
        let design = RocketDesign {
            id: crate::rocket::RocketDesignId(project_id.0),
            name: name.clone(),
            stage_groups,
        };
        let project = RocketProject::new(project_id, design, balance_cfg);
        self.rocket_projects.push(project);
        Some(GameEvent::project(crate::project::ProjectKind::Rocket, name, ProjectEvent::DesignStarted))
    }

    /// Why a rocket design cannot be called `name`; `except` is the one
    /// being renamed. Units are numbered by their design's name, so two
    /// designs with one name could not be told apart
    /// (29_SPACECRAFT_UI.md §4c).
    pub fn rocket_name_problem(&self, name: &str, except: Option<RocketProjectId>) -> Option<String> {
        if name.is_empty() {
            return Some("Name cannot be empty".into());
        }
        let taken = self.rocket_projects.iter().find(|p| p.design.name == name && Some(p.project_id) != except)?;
        Some(format!("There is already a {}design called {name}", if taken.retired { "retired " } else { "" }))
    }

    /// What to call a variant of `parent` unless the player says
    /// otherwise: the family's name and the next free letter.
    pub fn next_variant_name(&self, parent: &RocketProject) -> String {
        let name = parent.design.name.as_str();
        let family = match name.rsplit_once(' ') {
            Some((family, letter)) if parent.variant_of.is_some()
                && letter.len() == 1 && letter.starts_with(|c: char| c.is_ascii_uppercase()) => family,
            _ => name,
        };
        ('B'..='Z').map(|c| c.to_string()).chain((2..).map(|n: u32| format!("mk {n}")))
            .map(|suffix| format!("{family} {suffix}"))
            .find(|n| self.rocket_name_problem(n, None).is_none()).expect("numbers do not run out")
    }

    /// Rename a rocket design, and what of it has not launched: units
    /// and stages on the shelf and in the works. Vehicles that have
    /// launched keep the name they flew under.
    pub fn rename_rocket(&mut self, id: RocketProjectId, name: &str) -> Result<(), String> {
        if let Some(why) = self.rocket_name_problem(name, Some(id)) {
            return Err(why);
        }
        let project = self.rocket_projects.iter_mut().find(|p| p.project_id == id).ok_or("No such design")?;
        let old = std::mem::replace(&mut project.design.name, name.into());
        self.manufacturing.rename_rocket(id, &old, name);
        Ok(())
    }

    /// Rocket projects that should be visible in the Rockets pane —
    /// everything the player hasn't retired, and no drafts, which belong
    /// to the mission scripts. Mirrors `visible_engine_projects`.
    pub fn visible_rocket_projects(&self) -> impl Iterator<Item = (usize, &RocketProject)> {
        self.rocket_projects.iter().enumerate()
            .filter(|(_, rp)| !rp.is_proposed() && !rp.retired)
    }

    /// Store a mission's draft rocket: a new project, or the draft of
    /// that id as it is now. No work has been done on a draft, so
    /// there is nothing of the old one to keep. A project past the
    /// draft is left alone.
    pub fn save_rocket_draft(
        &mut self, id: RocketProjectId, name: String, stage_groups: Vec<Vec<crate::stage::Stage>>, balance_cfg: &BalanceConfig,
    ) {
        let design = RocketDesign { id: crate::rocket::RocketDesignId(id.0), name, stage_groups };
        let draft = RocketProject::new_proposed(id, design, balance_cfg);
        match self.rocket_projects.iter_mut().find(|rp| rp.project_id == id) {
            Some(rp) if rp.is_proposed() => *rp = draft,
            Some(_) => {}
            None => self.rocket_projects.push(draft),
        }
    }

    /// Start work on a draft rocket and on the draft engines it uses.
    /// What started, engines first; empty when it is not a draft.
    pub fn start_draft(&mut self, id: RocketProjectId) -> Vec<GameEvent> {
        let Some(draft) = self.rocket_projects.iter().find(|rp| rp.project_id == id && rp.is_proposed()) else {
            return Vec::new();
        };
        let mut starting: Vec<ProjectRef> = self.engine_projects.iter()
            .filter(|ep| ep.is_proposed() && uses_engine(draft, ep)).map(|ep| ProjectRef::Engine(ep.project_id)).collect();
        starting.push(ProjectRef::Rocket(id));
        starting.into_iter()
            .filter_map(|r| Some(GameEvent::project(r.kind(), self.promote_proposed(r)?, ProjectEvent::DesignStarted)))
            .collect()
    }

    /// Drop the draft rockets no mission script flies, and the draft
    /// engines no draft rocket uses. Not while a designer or an editor
    /// is open: what it has made is not in a script yet.
    pub fn sweep_drafts(&mut self) {
        let scripts = &self.mission_scripts;
        self.rocket_projects.retain(|rp| {
            !rp.is_proposed() || scripts.iter().flat_map(|s| &s.roles).any(|r| r.project == rp.project_id)
        });
        let rockets = &self.rocket_projects;
        self.engine_projects.retain(|ep| !ep.is_proposed() || rockets.iter().any(|rp| uses_engine(rp, ep)));
    }
}

/// Whether a stage of `rocket` flies `engine`.
fn uses_engine(rocket: &RocketProject, engine: &EngineProject) -> bool {
    rocket.design.stage_groups.iter().flatten().any(|s| s.engine.id == engine.design.id)
}

// ── Projects across the three lists ──────────────────────────────────
//
// Engines, rockets and reactors are three `Vec`s of one generic
// `DesignProject`. Everything that doesn't care which kind it is
// holding goes through `ProjectRef` and the `ProjectCore` view below,
// so adding a fourth kind means adding a list and an arm here, not a
// fourth copy of every method.

impl Company {
    /// The project `r` points at, whichever list it lives in.
    pub fn project(&self, r: ProjectRef) -> Option<&dyn ProjectCore> {
        match r {
            ProjectRef::Engine(id) => self.engine_projects.iter()
                .find(|p| p.project_id == id).map(|p| p as &dyn ProjectCore),
            ProjectRef::Rocket(id) => self.rocket_projects.iter()
                .find(|p| p.project_id == id).map(|p| p as &dyn ProjectCore),
            ProjectRef::Reactor(id) => self.reactor_projects.iter()
                .find(|p| p.project_id == id).map(|p| p as &dyn ProjectCore),
        }
    }

    pub fn project_mut(&mut self, r: ProjectRef) -> Option<&mut dyn ProjectCore> {
        match r {
            ProjectRef::Engine(id) => self.engine_projects.iter_mut()
                .find(|p| p.project_id == id).map(|p| p as &mut dyn ProjectCore),
            ProjectRef::Rocket(id) => self.rocket_projects.iter_mut()
                .find(|p| p.project_id == id).map(|p| p as &mut dyn ProjectCore),
            ProjectRef::Reactor(id) => self.reactor_projects.iter_mut()
                .find(|p| p.project_id == id).map(|p| p as &mut dyn ProjectCore),
        }
    }

    /// Position of `r` in its kind's list, for the few APIs still
    /// addressed by index (build orders, auto-build targets).
    pub fn list_index(&self, r: ProjectRef) -> Option<usize> {
        match r {
            ProjectRef::Engine(id) => self.engine_projects.iter().position(|p| p.project_id == id),
            ProjectRef::Rocket(id) => self.rocket_projects.iter().position(|p| p.project_id == id),
            ProjectRef::Reactor(id) => self.reactor_projects.iter().position(|p| p.project_id == id),
        }
    }

    /// Every project: engines, then rockets, then reactors — the order
    /// the daily tick and the auto-assigner have always walked them.
    pub fn projects(&self) -> impl Iterator<Item = &dyn ProjectCore> {
        self.engine_projects.iter().map(|p| p as &dyn ProjectCore)
            .chain(self.rocket_projects.iter().map(|p| p as &dyn ProjectCore))
            .chain(self.reactor_projects.iter().map(|p| p as &dyn ProjectCore))
    }

    pub fn projects_mut(&mut self) -> impl Iterator<Item = &mut dyn ProjectCore> {
        self.engine_projects.iter_mut().map(|p| p as &mut dyn ProjectCore)
            .chain(self.rocket_projects.iter_mut().map(|p| p as &mut dyn ProjectCore))
            .chain(self.reactor_projects.iter_mut().map(|p| p as &mut dyn ProjectCore))
    }

    /// The projects of one kind a pane shows — not `Proposed`, not
    /// retired — in list order. Pane selections index this.
    pub fn visible_projects(&self, kind: ProjectKind) -> Box<dyn Iterator<Item = &dyn ProjectCore> + '_> {
        let all: Box<dyn Iterator<Item = &dyn ProjectCore>> = match kind {
            ProjectKind::Engine => Box::new(self.engine_projects.iter().map(|p| p as &dyn ProjectCore)),
            ProjectKind::Rocket => Box::new(self.rocket_projects.iter().map(|p| p as &dyn ProjectCore)),
            ProjectKind::Reactor => Box::new(self.reactor_projects.iter().map(|p| p as &dyn ProjectCore)),
        };
        Box::new(all.filter(|p| !p.is_proposed() && !p.retired()))
    }

    /// Put an idle engineering team on `r`. False if none is idle or
    /// `r` is gone.
    pub fn add_team(&mut self, r: ProjectRef) -> bool {
        if self.unassigned_team_count() == 0 {
            return false;
        }
        match self.project_mut(r) {
            Some(p) => {
                *p.teams_assigned_mut() += 1;
                true
            }
            None => false,
        }
    }

    /// Take one team off `r`. False if it had none or is gone.
    pub fn remove_team(&mut self, r: ProjectRef) -> bool {
        match self.project_mut(r) {
            Some(p) if p.teams_assigned() > 0 => {
                *p.teams_assigned_mut() -= 1;
                true
            }
            _ => false,
        }
    }

    /// Move one team from the busiest *other* project onto `target`.
    /// Returns the donor's name. Ties go to the earliest in
    /// engines-rockets-reactors list order.
    pub fn steal_team_to(&mut self, target: ProjectRef) -> Option<String> {
        self.project(target)?;
        let (donor, name) = self.projects()
            .filter(|p| p.project_ref() != target && p.teams_assigned() > 0)
            .fold(None::<(ProjectRef, u32, String)>, |best, p| match best {
                Some(b) if p.teams_assigned() <= b.1 => Some(b),
                _ => Some((p.project_ref(), p.teams_assigned(), p.name().to_string())),
            })
            .map(|(r, _, name)| (r, name))?;
        *self.project_mut(donor)?.teams_assigned_mut() -= 1;
        *self.project_mut(target)?.teams_assigned_mut() += 1;
        Some(name)
    }

    /// Start a revision on `r`: what got queued, or `None` if `r` is
    /// gone, not in Testing, or has nothing to revise.
    pub fn start_revision(&mut self, r: ProjectRef) -> Option<RevisionPlan> {
        self.project_mut(r)?.begin_revision()
    }

    /// Promote a `Proposed` draft to `InDesign`. The project's name on
    /// success (for logging); `None` if `r` is gone or isn't a draft.
    pub fn promote_proposed(&mut self, r: ProjectRef) -> Option<String> {
        let p = self.project_mut(r)?;
        if !p.is_proposed() {
            return None;
        }
        p.promote_to_in_design();
        Some(p.name().to_string())
    }

    /// Delete a `Proposed` draft. Silently no-ops on anything else —
    /// defensive, so a stale id can never delete real work.
    pub fn delete_proposed(&mut self, r: ProjectRef) {
        match r {
            ProjectRef::Engine(id) =>
                self.engine_projects.retain(|p| !(p.project_id == id && p.is_proposed())),
            ProjectRef::Rocket(id) =>
                self.rocket_projects.retain(|p| !(p.project_id == id && p.is_proposed())),
            ProjectRef::Reactor(id) =>
                self.reactor_projects.retain(|p| !(p.project_id == id && p.is_proposed())),
        }
    }

    /// Accept the uprates on offer on `r` (21_ENGINES.md step 7), so the
    /// next revision actualises them: the project's name and how many.
    pub fn accept_uprates(&mut self, r: ProjectRef) -> Option<(String, usize)> {
        let p = self.project_mut(r)?;
        let n = p.accept_uprates();
        Some((p.name().to_string(), n))
    }

    /// Flip auto-revise on `r`; the project's name and the new setting.
    pub fn toggle_auto_revise(&mut self, r: ProjectRef) -> Option<(String, bool)> {
        let p = self.project_mut(r)?;
        let flag = p.auto_revise_mut();
        *flag = !*flag;
        let on = *flag;
        Some((p.name().to_string(), on))
    }

    /// Flip a project's auto-retrofit flag; the new state.
    pub fn toggle_auto_retrofit(&mut self, r: ProjectRef) -> Option<(String, bool)> {
        let p = self.project_mut(r)?;
        let flag = p.auto_retrofit_mut();
        *flag = !*flag;
        let on = *flag;
        Some((p.name().to_string(), on))
    }

    /// Put every idle engineering team to work, each on the
    /// least-staffed committed project at that moment. An idle team is
    /// pure waste — testing and revising consume work just as designing
    /// does — so the only real decision is which project to *move* a
    /// team to, and that stays manual (`+` steals from the busiest).
    ///
    /// Drafts (`Proposed`) and retired designs are skipped. Ties resolve
    /// to the earliest in engines-rockets-reactors list order.
    pub fn auto_assign_idle_engineering_teams(&mut self) {
        while self.unassigned_team_count() > 0 {
            let target = self.projects()
                .filter(|p| !p.is_proposed() && !p.retired())
                .min_by_key(|p| p.teams_assigned())
                .map(|p| p.project_ref());
            // Nothing to work on — the teams stay idle and the
            // Overview's next-steps panel prompts for a project.
            let Some(target) = target else { break };
            if !self.add_team(target) {
                break;
            }
        }
    }
}
