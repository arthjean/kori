// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The update button's state, derived only from what `kori-update` prints.
//!
//! [`Machine::apply`] is the whole of Update State Transitions in the PRD: one
//! arm per row, and a pair the table does not list leaves the state as it
//! was. It touches no process, no file and no window, so every row is held by
//! a unit test. What a transition asks the world to do (spawn `install`, put a
//! command on the clipboard) comes back as an [`Effect`] for the caller to
//! carry out.

use std::path::PathBuf;

use super::line::Line;

/// Which way an update can reach this copy, as `kori-update status` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The updater downloads, stages and switches the version itself.
    SelfUpdate,
    /// The verified package is handed to PackageKit.
    Packagekit,
    /// The operator is sent to the release page.
    Notify,
}

/// The step a failure happened in, which decides what a retry runs and which
/// glyph the button draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Check,
    Download,
    Install,
}

/// Why `UpToDate` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// The latest signed release is not above this one.
    None,
    /// The feed carries no signed release at all.
    NoRelease,
}

/// Why a step failed, as the updater named it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The release could not be trusted (`refused`), with its reason.
    Refused(String),
    /// The step could not finish (`failed`), with its reason.
    Failed(String),
    /// PackageKit cannot install here: `command` does it from a terminal.
    Manual { command: String },
    /// The updater ended without a final event.
    UpdaterCrashed,
}

/// The ten states of the button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// No updater to drive; `reason` says why in operator language.
    Unavailable {
        reason: String,
    },
    Idle,
    Checking,
    UpToDate {
        detail: Detail,
    },
    Available {
        version: String,
        route: Route,
    },
    Downloading {
        version: String,
        percent: Option<u8>,
    },
    Installing {
        version: String,
        percent: Option<u8>,
    },
    /// A tarball update is staged; `orchestrator` is the `kori-update` that
    /// finishes it.
    Ready {
        version: String,
        orchestrator: PathBuf,
    },
    /// The running window or daemon is not the installed version.
    RestartNeeded,
    Failed {
        step: Step,
        reason: Reason,
        /// The release the step was about, when one was known.
        version: Option<String>,
    },
}

impl UpdateState {
    /// Whether a `kori-update` step is running, so a click spawns nothing.
    pub fn is_running(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Installing { .. }
        )
    }

    /// The states a check may start from.
    fn may_check(&self) -> bool {
        matches!(
            self,
            Self::Idle
                | Self::UpToDate { .. }
                | Self::Failed {
                    step: Step::Check,
                    ..
                }
        )
    }

    fn version(&self) -> Option<&str> {
        match self {
            Self::Available { version, .. }
            | Self::Downloading { version, .. }
            | Self::Installing { version, .. }
            | Self::Ready { version, .. } => Some(version),
            Self::Failed { version, .. } => version.as_deref(),
            _ => None,
        }
    }
}

/// Which `kori-update` run a line or an exit belongs to. Only the four that
/// move the button are fed to the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// `check`, asked for by a click.
    Check,
    /// `check --if-due`, run at start and hourly when `auto_check` is on. It
    /// does not spin the button: a due check that turns out not to be due
    /// prints `skipped` and must leave nothing behind.
    DueCheck,
    /// `download`, or `download --package`.
    Download,
    /// `install`.
    Install,
}

impl Job {
    fn step(self) -> Step {
        match self {
            Job::Check | Job::DueCheck => Step::Check,
            Job::Download => Step::Download,
            Job::Install => Step::Install,
        }
    }
}

/// What a transition asks the caller to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Run `kori-update install`: a package download just finished.
    SpawnInstall,
    /// Put this text on the clipboard.
    Copy(String),
}

/// What reaches the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// A run of `job` was spawned.
    Spawned(Job),
    /// A line a run of `job` printed.
    Line(Job, Line),
    /// A run of `job` ended. `final_event` is whether it printed an event
    /// that ends a run before it did.
    Exited { job: Job, final_event: bool },
    /// The daemon link or the binary on disk says this window is stale.
    Stale,
}

/// The button's state and what it needs to read the next line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub state: UpdateState,
    /// The route `status` reported, which `available` does not carry.
    pub route: Route,
    /// The state held before the running step was spawned, which `busy`
    /// returns to.
    before: Option<UpdateState>,
    /// A stale signal that arrived during a download or an install, applied
    /// when the step ends.
    stale_pending: bool,
    /// A one-off sentence the tooltip shows instead of the state's own, until
    /// the next action: `busy`, `cancelled`, a manual command, a restart's
    /// outcome.
    pub notice: Option<String>,
}

impl Machine {
    pub fn new(state: UpdateState) -> Self {
        Self {
            state,
            route: Route::Notify,
            before: None,
            stale_pending: false,
            notice: None,
        }
    }

    /// Fold one input in. Returns what the caller has to do about it.
    pub fn apply(&mut self, input: Input) -> Vec<Effect> {
        let mut effects = Vec::new();
        match input {
            Input::Spawned(job) => self.spawned(job),
            Input::Line(job, line) => self.line(job, line, &mut effects),
            Input::Exited { job, final_event } => {
                if !final_event && job != Job::DueCheck && self.state.is_running() {
                    self.state = UpdateState::Failed {
                        step: job.step(),
                        reason: Reason::UpdaterCrashed,
                        version: self.state.version().map(str::to_owned),
                    };
                    self.step_ended();
                }
            }
            Input::Stale => match self.state {
                UpdateState::Downloading { .. } | UpdateState::Installing { .. } => {
                    self.stale_pending = true;
                }
                // Restarting needs the updater, which is what is missing.
                UpdateState::Unavailable { .. } => {}
                // The restart `Ready` offers already ends the staleness, and
                // it is the only one that applies the staged version:
                // `RestartNeeded` would restart without `--apply`.
                UpdateState::Ready { .. } => {}
                _ => self.state = UpdateState::RestartNeeded,
            },
        }
        effects
    }

    fn spawned(&mut self, job: Job) {
        let before = self.state.clone();
        let next = match (job, &self.state) {
            (Job::Check, state) if state.may_check() => UpdateState::Checking,
            (
                Job::Download,
                UpdateState::Available { version, .. }
                | UpdateState::Failed {
                    step: Step::Download,
                    version: Some(version),
                    ..
                },
            ) => UpdateState::Downloading {
                version: version.clone(),
                percent: Some(0),
            },
            (
                Job::Install,
                UpdateState::Failed {
                    step: Step::Install,
                    version: Some(version),
                    ..
                },
            ) => UpdateState::Installing {
                version: version.clone(),
                percent: None,
            },
            _ => return,
        };
        self.before = Some(before);
        self.notice = None;
        self.state = next;
    }

    fn line(&mut self, job: Job, line: Line, effects: &mut Vec<Effect>) {
        // A due check moves the button only once it has something to say,
        // and only from a state a check could have started from.
        let checking = match job {
            Job::DueCheck => self.state.may_check(),
            Job::Check => self.state == UpdateState::Checking,
            Job::Download | Job::Install => false,
        };
        // Each step's own lines move it; another run's never do.
        let downloading =
            job == Job::Download && matches!(self.state, UpdateState::Downloading { .. });
        let installing =
            job == Job::Install && matches!(self.state, UpdateState::Installing { .. });
        match line {
            Line::Skipped => {}
            Line::Busy => {
                if job == Job::DueCheck {
                    return;
                }
                if self.state.is_running()
                    && let Some(before) = self.before.take()
                {
                    self.state = before;
                    self.notice = Some(super::copy::BUSY.to_owned());
                }
            }
            Line::Available { version } if checking => {
                self.state = UpdateState::Available {
                    version,
                    route: self.route,
                };
            }
            Line::UpToDate { .. } if checking => {
                self.state = UpdateState::UpToDate {
                    detail: Detail::None,
                };
            }
            Line::NoRelease if checking => {
                self.state = UpdateState::UpToDate {
                    detail: Detail::NoRelease,
                };
            }
            Line::Refused { reason } if checking => self.fail(Step::Check, Reason::Refused(reason)),
            Line::Failed { reason, .. } if checking => {
                self.fail(Step::Check, Reason::Failed(reason));
            }
            Line::Progress { percent } if job != Job::DueCheck => match &mut self.state {
                UpdateState::Downloading { percent: at, .. }
                | UpdateState::Installing { percent: at, .. } => *at = percent,
                _ => {}
            },
            Line::Downloaded {
                version,
                orchestrator,
                ..
            } if downloading => {
                if self.route == Route::Packagekit {
                    self.state = UpdateState::Installing {
                        version,
                        percent: None,
                    };
                    effects.push(Effect::SpawnInstall);
                } else {
                    self.state = UpdateState::Ready {
                        version,
                        orchestrator: PathBuf::from(orchestrator),
                    };
                    // A staged update restarts onto the installed version
                    // anyway, which is what a stale signal asked for.
                    self.stale_pending = false;
                    self.step_ended();
                }
            }
            // `download` verifies the latest release again, and answers this
            // when it is no longer above the running one.
            Line::UpToDate { .. } if downloading => {
                self.state = UpdateState::UpToDate {
                    detail: Detail::None,
                };
                self.step_ended();
            }
            Line::Refused { reason } if downloading => {
                self.fail(Step::Download, Reason::Refused(reason));
            }
            Line::Failed { reason, .. } if downloading => {
                self.fail(Step::Download, Reason::Failed(reason));
            }
            Line::Installed { .. } if installing => {
                self.state = UpdateState::RestartNeeded;
                self.step_ended();
            }
            Line::Cancelled if installing => {
                if let UpdateState::Installing { version, .. } = &self.state {
                    self.state = UpdateState::Available {
                        version: version.clone(),
                        route: Route::Packagekit,
                    };
                    self.notice = Some(super::copy::CANCELLED.to_owned());
                    self.step_ended();
                }
            }
            Line::Manual { command } if installing => {
                effects.push(Effect::Copy(command.clone()));
                self.fail(Step::Install, Reason::Manual { command });
            }
            Line::Failed { reason, .. } if installing => {
                self.fail(Step::Install, Reason::Failed(reason));
            }
            _ => {}
        }
    }

    fn fail(&mut self, step: Step, reason: Reason) {
        self.state = UpdateState::Failed {
            step,
            reason,
            version: self.state.version().map(str::to_owned),
        };
        self.step_ended();
    }

    /// A step's final event landed: a stale signal held back during it now
    /// applies.
    fn step_ended(&mut self) {
        self.before = None;
        if std::mem::take(&mut self.stale_pending) {
            self.state = UpdateState::RestartNeeded;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(step: Step, reason: Reason, version: Option<&str>) -> UpdateState {
        UpdateState::Failed {
            step,
            reason,
            version: version.map(str::to_owned),
        }
    }

    fn available(route: Route) -> UpdateState {
        UpdateState::Available {
            version: "9.9.9".into(),
            route,
        }
    }

    fn downloading(percent: Option<u8>) -> UpdateState {
        UpdateState::Downloading {
            version: "9.9.9".into(),
            percent,
        }
    }

    fn installing(percent: Option<u8>) -> UpdateState {
        UpdateState::Installing {
            version: "9.9.9".into(),
            percent,
        }
    }

    fn ready() -> UpdateState {
        UpdateState::Ready {
            version: "9.9.9".into(),
            orchestrator: "/k/lib/kori/9.9.9/bin/kori-update".into(),
        }
    }

    /// One state of each kind the table names, failures in each step and
    /// both routes included.
    fn every_state() -> Vec<UpdateState> {
        vec![
            UpdateState::Unavailable { reason: "x".into() },
            UpdateState::Idle,
            UpdateState::Checking,
            UpdateState::UpToDate {
                detail: Detail::None,
            },
            UpdateState::UpToDate {
                detail: Detail::NoRelease,
            },
            available(Route::SelfUpdate),
            available(Route::Packagekit),
            available(Route::Notify),
            downloading(Some(40)),
            installing(None),
            ready(),
            UpdateState::RestartNeeded,
            failed(Step::Check, Reason::Failed("network".into()), None),
            failed(Step::Download, Reason::Failed("io".into()), Some("9.9.9")),
            failed(
                Step::Install,
                Reason::Failed("packagekit".into()),
                Some("9.9.9"),
            ),
        ]
    }

    fn every_line() -> Vec<Line> {
        vec![
            Line::Available {
                version: "9.9.9".into(),
            },
            Line::UpToDate {
                version: "1.0.0".into(),
            },
            Line::NoRelease,
            Line::Refused {
                reason: "bad_signature".into(),
            },
            Line::Failed {
                reason: "network".into(),
                code: None,
                details: None,
            },
            Line::Skipped,
            Line::Busy,
            Line::Progress { percent: Some(55) },
            Line::Progress { percent: None },
            Line::Downloaded {
                version: "9.9.9".into(),
                orchestrator: "/k/lib/kori/9.9.9/bin/kori-update".into(),
                package: None,
            },
            Line::Installed {
                version: "9.9.9".into(),
            },
            Line::Cancelled,
            Line::Manual {
                command: "sudo dnf install /c/kori.rpm".into(),
            },
            Line::Config { auto_check: true },
        ]
    }

    fn run(machine: &Machine, input: Input) -> (Machine, Vec<Effect>) {
        let mut next = machine.clone();
        let effects = next.apply(input);
        (next, effects)
    }

    /// The table, row by row: what each input does from each state it names.
    /// Everything not listed here is checked by the exhaustive test below to
    /// leave the state unchanged.
    fn expected(state: &UpdateState, route: Route, input: &Input) -> Option<UpdateState> {
        use UpdateState as S;
        let in_check = matches!(state, S::Checking);
        let downloading_now = matches!(state, S::Downloading { .. });
        let installing_now = matches!(state, S::Installing { .. });
        match input {
            Input::Spawned(Job::Check) if state.may_check() => Some(S::Checking),
            Input::Spawned(Job::Download)
                if matches!(
                    state,
                    S::Available { .. }
                        | S::Failed {
                            step: Step::Download,
                            ..
                        }
                ) =>
            {
                Some(downloading(Some(0)))
            }
            Input::Spawned(Job::Install)
                if matches!(
                    state,
                    S::Failed {
                        step: Step::Install,
                        ..
                    }
                ) =>
            {
                Some(installing(None))
            }
            Input::Line(Job::Check, Line::Available { version }) if in_check => {
                Some(S::Available {
                    version: version.clone(),
                    route,
                })
            }
            Input::Line(Job::Check, Line::UpToDate { .. }) if in_check => Some(S::UpToDate {
                detail: Detail::None,
            }),
            Input::Line(Job::Check, Line::NoRelease) if in_check => Some(S::UpToDate {
                detail: Detail::NoRelease,
            }),
            Input::Line(Job::Check, Line::Refused { reason }) if in_check => {
                Some(failed(Step::Check, Reason::Refused(reason.clone()), None))
            }
            Input::Line(Job::Check, Line::Failed { reason, .. }) if in_check => {
                Some(failed(Step::Check, Reason::Failed(reason.clone()), None))
            }
            Input::Line(_, Line::Progress { percent }) if downloading_now => {
                Some(downloading(*percent))
            }
            Input::Line(_, Line::Progress { percent }) if installing_now => {
                Some(installing(*percent))
            }
            Input::Line(Job::Download, Line::Downloaded { .. }) if downloading_now => {
                Some(if route == Route::Packagekit {
                    installing(None)
                } else {
                    ready()
                })
            }
            Input::Line(Job::Download, Line::UpToDate { .. }) if downloading_now => {
                Some(S::UpToDate {
                    detail: Detail::None,
                })
            }
            Input::Line(Job::Download, Line::Refused { reason }) if downloading_now => {
                Some(failed(
                    Step::Download,
                    Reason::Refused(reason.clone()),
                    Some("9.9.9"),
                ))
            }
            Input::Line(Job::Download, Line::Failed { reason, .. }) if downloading_now => {
                Some(failed(
                    Step::Download,
                    Reason::Failed(reason.clone()),
                    Some("9.9.9"),
                ))
            }
            Input::Line(Job::Install, Line::Installed { .. }) if installing_now => {
                Some(S::RestartNeeded)
            }
            Input::Line(Job::Install, Line::Cancelled) if installing_now => {
                Some(available(Route::Packagekit))
            }
            Input::Line(Job::Install, Line::Manual { command }) if installing_now => Some(failed(
                Step::Install,
                Reason::Manual {
                    command: command.clone(),
                },
                Some("9.9.9"),
            )),
            Input::Line(Job::Install, Line::Failed { reason, .. }) if installing_now => Some(
                failed(Step::Install, Reason::Failed(reason.clone()), Some("9.9.9")),
            ),
            Input::Exited {
                job,
                final_event: false,
            } if state.is_running() => {
                Some(failed(job.step(), Reason::UpdaterCrashed, state.version()))
            }
            Input::Stale => match state {
                S::Downloading { .. }
                | S::Installing { .. }
                | S::Unavailable { .. }
                | S::Ready { .. } => None,
                _ => Some(S::RestartNeeded),
            },
            _ => None,
        }
    }

    #[test]
    fn every_row_of_the_table_and_nothing_else_moves_the_state() {
        for route in [Route::SelfUpdate, Route::Packagekit, Route::Notify] {
            for state in every_state() {
                let mut inputs = vec![
                    Input::Spawned(Job::Check),
                    Input::Spawned(Job::Download),
                    Input::Spawned(Job::Install),
                    Input::Stale,
                ];
                for job in [Job::Check, Job::Download, Job::Install] {
                    for line in every_line() {
                        inputs.push(Input::Line(job, line));
                    }
                    for final_event in [true, false] {
                        inputs.push(Input::Exited { job, final_event });
                    }
                }
                for input in inputs {
                    let mut machine = Machine::new(state.clone());
                    machine.route = route;
                    // `busy` returns to the state held before a spawn, which
                    // its own test covers.
                    if matches!(input, Input::Line(_, Line::Busy)) {
                        continue;
                    }
                    let (next, _) = run(&machine, input.clone());
                    let want = expected(&state, route, &input).unwrap_or_else(|| state.clone());
                    assert_eq!(next.state, want, "{state:?} + {input:?} on {route:?}");
                }
            }
        }
    }

    #[test]
    fn busy_returns_to_the_state_held_before_the_spawn_and_says_so() {
        for (start, job) in [
            (UpdateState::Idle, Job::Check),
            (available(Route::SelfUpdate), Job::Download),
            (
                failed(
                    Step::Install,
                    Reason::Failed("packagekit".into()),
                    Some("9.9.9"),
                ),
                Job::Install,
            ),
        ] {
            let mut machine = Machine::new(start.clone());
            machine.apply(Input::Spawned(job));
            assert!(machine.state.is_running());
            machine.apply(Input::Line(job, Line::Busy));
            assert_eq!(machine.state, start);
            assert_eq!(machine.notice.as_deref(), Some(crate::update::copy::BUSY));
        }
    }

    #[test]
    fn a_package_download_hands_over_to_install_and_a_tarball_one_is_ready() {
        let mut machine = Machine::new(available(Route::Packagekit));
        machine.route = Route::Packagekit;
        machine.apply(Input::Spawned(Job::Download));
        let effects = machine.apply(Input::Line(
            Job::Download,
            Line::Downloaded {
                version: "9.9.9".into(),
                orchestrator: "/usr/bin/kori-update".into(),
                package: Some("/c/kori.rpm".into()),
            },
        ));
        assert_eq!(effects, [Effect::SpawnInstall]);
        assert_eq!(machine.state, installing(None));

        let mut machine = Machine::new(available(Route::SelfUpdate));
        machine.route = Route::SelfUpdate;
        machine.apply(Input::Spawned(Job::Download));
        machine.apply(Input::Line(
            Job::Download,
            Line::Progress { percent: Some(7) },
        ));
        assert_eq!(machine.state, downloading(Some(7)));
        let effects = machine.apply(Input::Line(
            Job::Download,
            Line::Downloaded {
                version: "9.9.9".into(),
                orchestrator: "/k/lib/kori/9.9.9/bin/kori-update".into(),
                package: None,
            },
        ));
        assert!(effects.is_empty());
        assert_eq!(machine.state, ready());
    }

    #[test]
    fn a_manual_answer_copies_its_command_and_a_cancel_says_so() {
        let mut machine = Machine::new(installing(Some(10)));
        let effects = machine.apply(Input::Line(
            Job::Install,
            Line::Manual {
                command: "sudo dnf install /c/kori.rpm".into(),
            },
        ));
        assert_eq!(
            effects,
            [Effect::Copy("sudo dnf install /c/kori.rpm".into())]
        );

        let mut machine = Machine::new(installing(Some(10)));
        machine.apply(Input::Line(Job::Install, Line::Cancelled));
        assert_eq!(machine.state, available(Route::Packagekit));
        assert_eq!(
            machine.notice.as_deref(),
            Some(crate::update::copy::CANCELLED)
        );
    }

    #[test]
    fn a_stale_signal_during_a_step_waits_for_its_final_event() {
        let mut machine = Machine::new(installing(None));
        machine.apply(Input::Stale);
        assert_eq!(machine.state, installing(None));
        machine.apply(Input::Line(
            Job::Install,
            Line::Failed {
                reason: "packagekit".into(),
                code: Some(16),
                details: None,
            },
        ));
        assert_eq!(machine.state, UpdateState::RestartNeeded);

        // Unless that event leads to Ready.
        let mut machine = Machine::new(downloading(Some(3)));
        machine.route = Route::SelfUpdate;
        machine.apply(Input::Stale);
        machine.apply(Input::Line(
            Job::Download,
            Line::Downloaded {
                version: "9.9.9".into(),
                orchestrator: "/k/lib/kori/9.9.9/bin/kori-update".into(),
                package: None,
            },
        ));
        assert_eq!(machine.state, ready());

        // Nor does a stale signal that arrives once it is Ready: the staged
        // version, which only Ready's restart applies, is kept.
        machine.apply(Input::Stale);
        assert_eq!(machine.state, ready());
    }

    #[test]
    fn a_due_check_moves_the_button_only_with_a_result() {
        let mut machine = Machine::new(UpdateState::Idle);
        machine.route = Route::SelfUpdate;
        machine.apply(Input::Spawned(Job::DueCheck));
        assert_eq!(machine.state, UpdateState::Idle);
        machine.apply(Input::Line(Job::DueCheck, Line::Skipped));
        machine.apply(Input::Exited {
            job: Job::DueCheck,
            final_event: true,
        });
        assert_eq!(machine.state, UpdateState::Idle);

        machine.apply(Input::Line(
            Job::DueCheck,
            Line::Available {
                version: "9.9.9".into(),
            },
        ));
        assert_eq!(machine.state, available(Route::SelfUpdate));

        // Never over a step the operator started.
        let mut machine = Machine::new(downloading(Some(3)));
        machine.apply(Input::Line(Job::DueCheck, Line::NoRelease));
        machine.apply(Input::Exited {
            job: Job::DueCheck,
            final_event: false,
        });
        assert_eq!(machine.state, downloading(Some(3)));
    }
}
