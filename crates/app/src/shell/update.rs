// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The update button beside the gear, and everything it drives.
//!
//! Modelled on t3code's `SidebarUpdatePill`: an icon-only button whose glyph
//! is the update state, one action per state, a popover above it that names
//! the state and the running versions, and a confirmation before any restart.
//! As in t3code, the popover takes the place of a tooltip
//! (`<Tooltip disabled={showReleaseNotesPopover}>`): its first line is the
//! sentence a tooltip would show, so the two never cover each other.
//!
//! Every state comes from `kori-update`'s lines through
//! [`crate::update::Machine`]; this module only runs the updater, carries out
//! what a transition asks for, and draws the result. The window opens no
//! network socket for any of it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use futures::StreamExt;
use gpui::{
    Animation, AnimationExt, App, Bounds, ClipboardItem, Context, Corner, Div, FocusHandle,
    PathBuilder, Pixels, SharedString, Stateful, Transformation, Window, canvas, div, percentage,
    point, prelude::*, px,
};

use crate::assets::Icon;
use crate::components::{Button, ButtonVariant, ControlState, focus_ring, icon, surface};
use crate::shell::Shell;
use crate::theme::TypeSize;
use crate::theme::{
    CONFIRM_WIDTH, FOCUS_RING, MENU_PADDING, MENU_RADIUS, RAIL_BUTTON, RAIL_BUTTON_GLYPH,
    RAIL_BUTTON_RADIUS, UPDATE_BADGE_GLYPH, UPDATE_BADGE_SIZE, UPDATE_DOT_SIZE,
    UPDATE_NOTES_MAX_HEIGHT, UPDATE_POPOVER_DELAY, UPDATE_POPOVER_WIDTH, UPDATE_RING_INSET,
    UPDATE_RING_STROKE, UPDATE_SPIN, color, space, text,
};
use crate::update::line::{self, Line, Status};
use crate::update::process::{self, Message};
use crate::update::{
    DUE_CHECK_INTERVAL, Effect, Input, Job, Machine, Motion, Route, Step, UpdateState,
    UpdaterSetup, WINDOW_VERSION, copy, route_of,
};

/// The update button's stop: after the last rail destination, before the
/// gear.
pub const RAIL_UPDATE_TAB: isize = 4;
/// The confirmation's two buttons, far above every screen stop.
const CONFIRM_TAB_LATER: isize = 2_000;
const CONFIRM_TAB_RESTART: isize = 2_001;

/// One run of `kori-update`, by what the window does with its lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Run {
    /// A step the button's state follows.
    Machine(Job),
    /// `status`, once at start and after an install.
    Status,
    /// `config`, read at start.
    Config,
    /// `config --auto-check on|off`.
    SetConfig(bool),
    /// `notes <version>`, when the popover first shows that version.
    Notes(String),
}

/// What the popover shows of a release's notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notes {
    Loading,
    Text(SharedString),
    /// Missing, refused or unreadable: the popover shows the versions only.
    Missing,
}

/// The lines of the popover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PopoverFacts {
    pub(crate) sentence: String,
    pub(crate) window: String,
    pub(crate) service: String,
    /// The verified notes of the pending release, as plain text.
    pub(crate) notes: Option<SharedString>,
    /// Whether "Restart Kori" is offered: there is an updater to run it, and
    /// no step of it is running.
    pub(crate) can_restart: bool,
}

/// The restart a confirmation is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Confirm {
    /// The version the daemon restarts on.
    pub(crate) version: String,
    /// `--apply <version>`, for a staged tarball update.
    pub(crate) apply: Option<String>,
    /// The `kori-update` that runs the restart.
    pub(crate) program: PathBuf,
}

/// What the shell keeps for the update button.
pub(crate) struct UpdateUi {
    pub(crate) setup: UpdaterSetup,
    pub(crate) machine: Machine,
    pub(crate) motion: Motion,
    /// What `status` said about this install.
    pub(crate) status: Option<Status>,
    /// `auto_check` as `config` printed it, `None` until it answers.
    pub(crate) auto_check: Option<bool>,
    /// Why the last change of the setting failed, shown beside it.
    pub(crate) config_error: Option<String>,
    /// The step in flight, so no second one starts beside it.
    pub(crate) running: Option<Job>,
    /// A package download finished; `install` runs once its process is gone
    /// and has released the run lock.
    install_after_download: bool,
    pub(crate) notes: HashMap<String, Notes>,
    pub(crate) focus: FocusHandle,
    /// The pointer is on the button, or on the popover.
    hovered: bool,
    popover_hovered: bool,
    hover_generation: u64,
    pub(crate) popover: bool,
    /// Escape closed the popover; it stays closed until focus leaves the
    /// button and comes back.
    suppressed: bool,
    pub(crate) confirm: Option<Confirm>,
    /// A confirmed restart waiting for the window's own run to release the
    /// lock: the orchestrator takes it first, and would answer `busy` to a
    /// window already gone.
    pub(crate) handoff: Option<Confirm>,
    later_focus: FocusHandle,
    restart_focus: FocusHandle,
    /// "Restart Kori" in the popover, the stop right after the button: Tab
    /// moves into the popover rather than past it, as in t3code.
    popover_focus: FocusHandle,
    /// The daemon version a stale signal was last raised for, and whether
    /// one was raised for a refused protocol, so each is raised once.
    stale_daemon: Option<String>,
    stale_protocol: bool,
    /// Every orchestrator this window started, with its arguments, for the
    /// tests that hold the hand-off to its contract.
    pub(crate) spawned: Vec<(PathBuf, Vec<String>)>,
    /// Bumped on each start of the hourly due check, so only one runs.
    due_watch: u64,
}

impl UpdateUi {
    pub(crate) fn new(setup: UpdaterSetup, motion: Motion, cx: &mut App) -> Self {
        let state = if setup.program.is_some() {
            UpdateState::Idle
        } else {
            UpdateState::Unavailable {
                reason: copy::NOT_INSTALLED.to_owned(),
            }
        };
        Self {
            setup,
            machine: Machine::new(state),
            motion,
            status: None,
            auto_check: None,
            config_error: None,
            running: None,
            install_after_download: false,
            notes: HashMap::new(),
            focus: cx.focus_handle().tab_index(RAIL_UPDATE_TAB).tab_stop(true),
            hovered: false,
            popover_hovered: false,
            hover_generation: 0,
            popover: false,
            suppressed: false,
            confirm: None,
            handoff: None,
            later_focus: cx
                .focus_handle()
                .tab_index(CONFIRM_TAB_LATER)
                .tab_stop(true),
            restart_focus: cx
                .focus_handle()
                .tab_index(CONFIRM_TAB_RESTART)
                .tab_stop(true),
            popover_focus: cx.focus_handle().tab_index(RAIL_UPDATE_TAB).tab_stop(true),
            stale_daemon: None,
            stale_protocol: false,
            spawned: Vec::new(),
            due_watch: 0,
        }
    }

    /// The sentence the popover leads with: a one-off notice, or the
    /// state's own.
    pub(crate) fn sentence(&self) -> String {
        self.machine
            .notice
            .clone()
            .unwrap_or_else(|| copy::tooltip(&self.machine.state))
    }

    /// The version a restart lands on: the staged one, else the installed
    /// one, else this window's.
    fn restart_version(&self) -> String {
        match &self.machine.state {
            UpdateState::Ready { version, .. } => version.clone(),
            _ => self
                .status
                .as_ref()
                .map(|status| status.version.clone())
                .unwrap_or_else(|| WINDOW_VERSION.to_owned()),
        }
    }
}

impl Shell {
    /// Ask the updater how this copy was installed and how it is set up, and
    /// start the hourly due check. Nothing reaches the network here: `status`
    /// and `config` read local files, and `check --if-due` opens no socket
    /// unless the operator turned the daily check on and a day has passed.
    pub(crate) fn start_updater(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Focus arriving by keyboard opens the popover; leaving lifts the
        // suppression Escape put on it.
        let focus = self.update.focus.clone();
        cx.on_focus(&focus, window, |shell, _, cx| {
            if crate::components::focus_visible() && !shell.update.suppressed {
                shell.open_update_popover(cx);
            }
        })
        .detach();
        cx.on_blur(&focus, window, |shell, window, cx| {
            shell.update.suppressed = false;
            shell.close_popover_unless_held(window, cx);
        })
        .detach();
        let inside = self.update.popover_focus.clone();
        cx.on_blur(&inside, window, |shell, window, cx| {
            shell.close_popover_unless_held(window, cx);
        })
        .detach();

        if self.update.setup.program.is_none() {
            return;
        }
        self.run_updater(Run::Status, cx);
        self.run_updater(Run::Config, cx);
        self.update.due_watch = self.update.due_watch.wrapping_add(1);
        let generation = self.update.due_watch;
        cx.spawn(async move |shell, cx| {
            loop {
                cx.background_executor().timer(DUE_CHECK_INTERVAL).await;
                let watching = shell.update(cx, |shell, cx| {
                    if shell.update.due_watch != generation {
                        return false;
                    }
                    shell.due_check(cx);
                    true
                });
                if !matches!(watching, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// `check --if-due`, when the daily check is on and nothing else runs.
    fn due_check(&mut self, cx: &mut Context<Self>) {
        if self.update.auto_check == Some(true) && self.update.running.is_none() {
            self.run_updater(Run::Machine(Job::DueCheck), cx);
        }
    }

    fn arguments(&self, run: &Run) -> Vec<String> {
        let words: &[&str] = match run {
            Run::Machine(Job::Check) => &["check"],
            Run::Machine(Job::DueCheck) => &["check", "--if-due"],
            Run::Machine(Job::Download) if self.update.machine.route == Route::Packagekit => {
                &["download", "--package"]
            }
            Run::Machine(Job::Download) => &["download"],
            Run::Machine(Job::Install) => &["install"],
            Run::Status => &["status"],
            Run::Config => &["config"],
            Run::SetConfig(true) => &["config", "--auto-check", "on"],
            Run::SetConfig(false) => &["config", "--auto-check", "off"],
            Run::Notes(version) => return vec!["notes".to_owned(), version.clone()],
        };
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    /// Start one run, and follow its lines until it exits.
    pub(crate) fn run_updater(&mut self, run: Run, cx: &mut Context<Self>) {
        let Some(program) = self.update.setup.program.clone() else {
            return;
        };
        if let Run::Machine(job) = run {
            self.update.machine.apply(Input::Spawned(job));
            self.update.running = Some(job);
        }
        let arguments = self.arguments(&run);
        let mut messages = process::run(&program, &arguments);
        cx.notify();
        cx.spawn(async move |shell, cx| {
            let mut final_event = false;
            while let Some(message) = messages.next().await {
                let alive = match message {
                    Message::Line(text) => match line::read(&text) {
                        Some(line) => {
                            final_event |= line.is_final();
                            let run = run.clone();
                            shell.update(cx, |shell, cx| shell.updater_line(run, line, cx))
                        }
                        None => Ok(()),
                    },
                    Message::Exit { code } => {
                        let run = run.clone();
                        shell.update(cx, |shell, cx| {
                            shell.updater_exit(run, final_event, code, cx)
                        })
                    }
                };
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn updater_line(&mut self, run: Run, line: Line, cx: &mut Context<Self>) {
        match run {
            Run::Machine(job) => {
                let installed = matches!(line, Line::Installed { .. });
                for effect in self.update.machine.apply(Input::Line(job, line)) {
                    match effect {
                        Effect::SpawnInstall => self.update.install_after_download = true,
                        Effect::Copy(text) => {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                    }
                }
                // A package replaced the binaries this window runs: ask the
                // updater where they are now.
                if installed {
                    self.run_updater(Run::Status, cx);
                }
            }
            Run::Status => {
                if let Line::Status(status) = line {
                    self.adopt_status(*status, cx);
                }
            }
            Run::Config | Run::SetConfig(_) => match line {
                Line::Config { auto_check } => {
                    let first = self.update.auto_check.is_none();
                    self.update.auto_check = Some(auto_check);
                    self.update.config_error = None;
                    if first && matches!(run, Run::Config) {
                        self.due_check(cx);
                    }
                }
                Line::Failed { reason, .. } => {
                    self.update.config_error = Some(config_failure(&reason));
                }
                _ => {}
            },
            Run::Notes(version) => {
                let notes = match line {
                    Line::Notes { text, .. } => Notes::Text(text.into()),
                    _ => Notes::Missing,
                };
                self.update.notes.insert(version, notes);
            }
        }
        cx.notify();
    }

    fn updater_exit(
        &mut self,
        run: Run,
        final_event: bool,
        code: Option<i32>,
        cx: &mut Context<Self>,
    ) {
        if !final_event && code != Some(0) {
            eprintln!("kori: kori-update {run:?} exited with {code:?} and no final event");
        }
        match run {
            Run::Machine(job) => {
                self.update
                    .machine
                    .apply(Input::Exited { job, final_event });
                if self.update.running == Some(job) {
                    self.update.running = None;
                }
                if std::mem::take(&mut self.update.install_after_download) {
                    self.run_updater(Run::Machine(Job::Install), cx);
                } else if self.update.running.is_none()
                    && let Some(confirm) = self.update.handoff.take()
                {
                    self.hand_off(confirm, cx);
                }
            }
            Run::SetConfig(_) if !final_event => {
                self.update.config_error = Some(config_failure("updater_crashed"));
            }
            Run::Notes(version) if !final_event => {
                self.update.notes.insert(version, Notes::Missing);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Take what `status` said: the route, whether this binary is still the
    /// installed one, and a restart outcome not shown yet.
    fn adopt_status(&mut self, status: Status, cx: &mut Context<Self>) {
        self.update.machine.route = route_of(&status.route);
        // A build from source has no installed copy to compare against.
        if status.method != "source"
            && process::is_other_binary(
                std::path::Path::new("/proc/self/exe"),
                std::path::Path::new(&status.kori),
            )
        {
            self.update.machine.apply(Input::Stale);
        }
        if let Some(last) = &status.last_outcome
            && let Some(file) = &self.update.setup.seen_file
            && process::seen_outcome(file) != Some(last.at)
        {
            self.update.machine.notice = Some(copy::outcome(last));
            if let Some(command) = &last.root_command {
                cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
            }
            if let Err(error) = process::mark_outcome_seen(file, last.at) {
                eprintln!("kori: could not record the update outcome as shown: {error}");
            }
        }
        self.update.status = Some(status);
    }

    /// Raise a stale signal for a daemon of another version, or one that
    /// refused this window's protocol. Each is raised once.
    pub(crate) fn follow_staleness(&mut self) -> bool {
        let mut changed = false;
        if let Some(status) = self.link.status()
            && status.daemon_version != WINDOW_VERSION
            && self.update.stale_daemon.as_deref() != Some(status.daemon_version.as_str())
        {
            self.update.stale_daemon = Some(status.daemon_version.clone());
            self.update.machine.apply(Input::Stale);
            changed = true;
        }
        if !self.update.stale_protocol && self.feed.protocol_refused() {
            self.update.stale_protocol = true;
            self.update.machine.apply(Input::Stale);
            changed = true;
        }
        changed
    }

    /// What one click on the button does, in the state it shows.
    pub(crate) fn update_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The window is leaving: a restart is waiting for the lock.
        if self.update.handoff.is_some() {
            return;
        }
        self.update.machine.notice = None;
        match self.update.machine.state.clone() {
            UpdateState::Idle
            | UpdateState::UpToDate { .. }
            | UpdateState::Failed {
                step: Step::Check, ..
            } => self.run_updater(Run::Machine(Job::Check), cx),
            UpdateState::Available {
                version,
                route: Route::Notify,
            } => cx.open_url(&copy::release_page(&version)),
            UpdateState::Available { .. }
            | UpdateState::Failed {
                step: Step::Download,
                ..
            } => self.run_updater(Run::Machine(Job::Download), cx),
            UpdateState::Failed {
                step: Step::Install,
                ..
            } => self.run_updater(Run::Machine(Job::Install), cx),
            UpdateState::Ready { .. } | UpdateState::RestartNeeded => self.open_confirm(window, cx),
            UpdateState::Checking
            | UpdateState::Downloading { .. }
            | UpdateState::Installing { .. }
            | UpdateState::Unavailable { .. } => {}
        }
        cx.notify();
    }

    /// Open the confirmation for the restart the current state calls for,
    /// or a plain restart onto the installed version.
    pub(crate) fn open_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A running step holds the lock until it ends, and its end decides
        // which restart there is to offer.
        if self.update.machine.state.is_running() || self.update.handoff.is_some() {
            return;
        }
        let (apply, program) = match &self.update.machine.state {
            UpdateState::Ready {
                version,
                orchestrator,
            } if self.update.machine.route == Route::SelfUpdate => {
                (Some(version.clone()), Some(orchestrator.clone()))
            }
            UpdateState::Ready { orchestrator, .. } => (None, Some(orchestrator.clone())),
            _ => (None, self.update.setup.program.clone()),
        };
        let Some(program) = program else {
            return;
        };
        self.update.popover = false;
        self.update.confirm = Some(Confirm {
            version: self.update.restart_version(),
            apply,
            program,
        });
        // The safe answer has the focus: a second Enter does not restart.
        window.focus(&self.update.later_focus);
        crate::components::set_focus_visible(true);
        cx.notify();
    }

    /// Close the confirmation without starting anything.
    pub(crate) fn dismiss_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update.confirm.take().is_some() {
            window.focus(&self.update.focus);
            cx.notify();
        }
    }

    /// Hand the restart to the orchestrator, and leave: at once, or once a
    /// daily check this window started has released the lock.
    pub(crate) fn confirm_restart(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.update.confirm.take() else {
            return;
        };
        if self.update.running.is_some() {
            self.update.handoff = Some(confirm);
            self.update.machine.notice = Some(copy::RESTART_WAITING.to_owned());
            cx.notify();
            return;
        }
        self.hand_off(confirm, cx);
    }

    fn hand_off(&mut self, confirm: Confirm, cx: &mut Context<Self>) {
        let arguments = process::restart_arguments(std::process::id(), confirm.apply.as_deref());
        match process::spawn_orchestrator(&confirm.program, &arguments) {
            Ok(_) => {
                self.update.spawned.push((confirm.program, arguments));
                if self.update.setup.quit_after_restart {
                    cx.quit();
                }
            }
            Err(error) => {
                self.update.machine.notice = Some(format!("Could not start the updater: {error}"));
            }
        }
        cx.notify();
    }

    /// Move focus between the confirmation's two buttons, so Tab never
    /// leaves it while it is open. Returns whether it was open.
    pub(crate) fn cycle_confirm_focus(&mut self, window: &mut Window) -> bool {
        if self.update.confirm.is_none() {
            return false;
        }
        if self.update.later_focus.is_focused(window) {
            window.focus(&self.update.restart_focus);
        } else {
            window.focus(&self.update.later_focus);
        }
        true
    }

    /// Escape: the confirmation first, then the popover, which then stays
    /// closed until focus leaves the button and returns.
    pub(crate) fn escape_update(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.update.confirm.is_some() {
            self.dismiss_confirm(window, cx);
            return true;
        }
        if self.update.popover {
            self.update.popover = false;
            self.update.suppressed = true;
            cx.notify();
            return true;
        }
        false
    }

    fn open_update_popover(&mut self, cx: &mut Context<Self>) {
        if self.update.confirm.is_some() {
            return;
        }
        self.update.popover = true;
        if let UpdateState::Available { version, .. } | UpdateState::Ready { version, .. } =
            &self.update.machine.state
            && !self.update.notes.contains_key(version)
        {
            let version = version.clone();
            self.update.notes.insert(version.clone(), Notes::Loading);
            self.run_updater(Run::Notes(version), cx);
        }
        cx.notify();
    }

    /// The pointer entered or left the button (`on_button`) or the popover.
    fn update_hover(&mut self, on_button: bool, hovered: bool, cx: &mut Context<Self>) {
        if on_button {
            self.update.hovered = hovered;
        } else {
            self.update.popover_hovered = hovered;
        }
        self.update.hover_generation = self.update.hover_generation.wrapping_add(1);
        let generation = self.update.hover_generation;
        // Opening waits for the pointer to rest; closing waits as long, so
        // the pointer can cross from the button to the popover.
        cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(UPDATE_POPOVER_DELAY).await;
            let _ = shell.update(cx, |shell, cx| {
                if shell.update.hover_generation != generation {
                    return;
                }
                let over = shell.update.hovered || shell.update.popover_hovered;
                if over && !shell.update.popover {
                    shell.open_update_popover(cx);
                } else if !over && shell.update.popover && !shell.keyboard_on_update() {
                    shell.update.popover = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Close the popover once neither the pointer nor the focus is on the
    /// button or inside the popover.
    fn close_popover_unless_held(&mut self, window: &Window, cx: &mut Context<Self>) {
        let held = self.update.hovered
            || self.update.popover_hovered
            || self.update.focus.is_focused(window)
            || self.update.popover_focus.is_focused(window);
        if !held && self.update.popover {
            self.update.popover = false;
            cx.notify();
        }
    }

    fn keyboard_on_update(&self) -> bool {
        // Read at the last render: whether the button held focus then.
        self.update_focused
    }

    /// The button, in the gear's square, with the glyph of its state.
    pub(crate) fn update_button(&self, cx: &mut Context<Self>) -> Div {
        let state = self.update.machine.state.clone();
        let control = match &state {
            UpdateState::Unavailable { reason } => ControlState::disabled(reason.clone()),
            _ => ControlState::Enabled,
        };
        let enabled = control.is_enabled();
        let button = focus_ring(
            surface::skin_to_edge(
                div()
                    .id("rail-update")
                    .debug_selector(|| "rail-update".to_owned()),
                "rail-update-skin",
                RAIL_BUTTON_RADIUS,
                FOCUS_RING,
                None,
                enabled.then(|| color::TEXT.alpha(color::NAV_WASH)),
            )
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(RAIL_BUTTON)
            .rounded(RAIL_BUTTON_RADIUS)
            .relative(),
            enabled,
        )
        .on_hover(cx.listener(|shell, hovered: &bool, _, cx| {
            shell.update_hover(true, *hovered, cx);
        }))
        .child(update_glyph(&state, &self.update.motion));
        let button = if enabled {
            button
                .track_focus(&self.update.focus)
                .cursor_pointer()
                .on_click(cx.listener(|shell, _, window, cx| shell.update_click(window, cx)))
        } else {
            button.cursor_default().opacity(0.6)
        };
        div()
            .relative()
            .flex_none()
            .child(button)
            // Pinned to the button's top-left corner, so the popover's
            // bottom-left sits just above it.
            .children(self.update.popover.then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .child(self.update_popover(cx))
            }))
    }

    /// What the popover states, line by line.
    pub(crate) fn popover_facts(&self) -> PopoverFacts {
        let service = match self.link.status() {
            Some(status) => format!("Service {}", status.daemon_version),
            None => "Service not connected".to_owned(),
        };
        let notes = match &self.update.machine.state {
            UpdateState::Available { version, .. } | UpdateState::Ready { version, .. } => {
                match self.update.notes.get(version) {
                    Some(Notes::Text(text)) => Some(text.clone()),
                    _ => None,
                }
            }
            _ => None,
        };
        PopoverFacts {
            sentence: self.update.sentence(),
            window: format!("Window {WINDOW_VERSION}"),
            service,
            notes,
            can_restart: self.update.setup.program.is_some()
                && !self.update.machine.state.is_running()
                && self.update.handoff.is_none(),
        }
    }

    /// The popover above the button: the state's sentence, the versions
    /// running, the verified notes of a pending release, and a restart.
    fn update_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let PopoverFacts {
            sentence,
            window: window_version,
            service,
            notes,
            can_restart,
        } = self.popover_facts();
        let card = div()
            .id("update-popover")
            .occlude()
            .w(UPDATE_POPOVER_WIDTH)
            .flex()
            .flex_col()
            .gap(space::SM)
            .p(MENU_PADDING + space::XS)
            .rounded(MENU_RADIUS)
            .bg(color::MENU.hsla())
            .border_1()
            .border_color(color::TEXT.alpha(0.10))
            .font_family(crate::theme::UI_FONT)
            .type_size(text::BODY)
            .text_color(color::TEXT.hsla())
            .on_hover(cx.listener(|shell, hovered: &bool, _, cx| {
                shell.update_hover(false, *hovered, cx);
            }))
            .child(
                div()
                    .debug_selector(|| "update-sentence".to_owned())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(sentence),
            )
            .child(
                div()
                    .flex()
                    .gap(space::MD)
                    .text_color(color::TEXT_MUTED.hsla())
                    .child(window_version)
                    .child(service),
            )
            .children(notes.map(|notes| {
                // Plain text: the notes are drawn as the characters they are,
                // never read as markup.
                div()
                    .id("update-notes")
                    .max_h(UPDATE_NOTES_MAX_HEIGHT)
                    .overflow_y_scroll()
                    .text_color(color::TEXT_MUTED.hsla())
                    .whitespace_normal()
                    .child(notes)
            }))
            .when(can_restart, |card| {
                card.child(
                    div().flex().justify_end().child(
                        Button::new("update-restart-kori", "Restart Kori")
                            .variant(ButtonVariant::Secondary)
                            .tab_index(RAIL_UPDATE_TAB)
                            .render()
                            .debug_selector(|| "update-restart-kori".to_owned())
                            .track_focus(&self.update.popover_focus)
                            .on_click(
                                cx.listener(|shell, _, window, cx| shell.open_confirm(window, cx)),
                            ),
                    ),
                )
            });
        gpui::deferred(
            gpui::anchored()
                .anchor(Corner::BottomLeft)
                .offset(point(px(0.0), -space::XS))
                .snap_to_window_with_margin(px(8.0))
                .child(card),
        )
        .with_priority(2)
    }

    /// The confirmation, over the whole window, when one is open.
    pub(crate) fn update_confirm(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let confirm = self.update.confirm.as_ref()?;
        let later = Button::new("confirm-later", copy::CONFIRM_LATER)
            .variant(ButtonVariant::Secondary)
            .tab_index(CONFIRM_TAB_LATER)
            .render()
            .debug_selector(|| "confirm-later".to_owned())
            .track_focus(&self.update.later_focus)
            .on_click(cx.listener(|shell, _, window, cx| shell.dismiss_confirm(window, cx)));
        let restart = Button::new("confirm-restart", copy::CONFIRM_RESTART)
            .variant(ButtonVariant::Primary)
            .tab_index(CONFIRM_TAB_RESTART)
            .render()
            .debug_selector(|| "confirm-restart".to_owned())
            .track_focus(&self.update.restart_focus)
            .on_click(cx.listener(|shell, _, _, cx| shell.confirm_restart(cx)));
        Some(
            div()
                .id("update-confirm-scrim")
                .occlude()
                // Laid over the shell, not inside it, so the keys the shell
                // handles are handled here too; the destination shortcuts are
                // left out, since the confirmation is answered first.
                .on_action(cx.listener(Self::on_focus_next))
                .on_action(cx.listener(Self::on_focus_previous))
                .on_action(cx.listener(Self::on_close_popover))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::hsla(0.0, 0.0, 0.0, 0.5))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|shell, _, window, cx| shell.dismiss_confirm(window, cx)),
                )
                .child(
                    div()
                        .id("update-confirm")
                        .occlude()
                        // A press on the card is not a press outside it.
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .w(CONFIRM_WIDTH)
                        .flex()
                        .flex_col()
                        .gap(space::MD)
                        .p(space::LG)
                        .rounded(MENU_RADIUS)
                        .bg(color::MENU.hsla())
                        .border_1()
                        .border_color(color::TEXT.alpha(0.10))
                        // Laid over the shell rather than inside it, so it
                        // sets the text the shell would have given it.
                        .font_family(crate::theme::UI_FONT)
                        .type_size(text::BODY)
                        .text_color(color::TEXT.hsla())
                        .child(
                            div()
                                .type_size(text::BODY_EMPHASIS)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(copy::CONFIRM_TITLE),
                        )
                        .child(
                            div()
                                .text_color(color::TEXT_MUTED.hsla())
                                .child(copy::confirm_body(&confirm.version)),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(space::SM)
                                .child(later)
                                .child(restart),
                        ),
                ),
        )
    }
}

/// The sentence a failed write of the daily-check setting shows.
fn config_failure(reason: &str) -> String {
    match reason {
        "config_unreadable" => {
            "The update settings file does not parse, so it was left as it is.".to_owned()
        }
        "updater_crashed" => copy::CRASHED
            .trim_end_matches(" Click to retry.")
            .to_owned(),
        _ => "The setting could not be saved.".to_owned(),
    }
}

/// What the button draws for a state: one glyph, and at most one of a
/// corner mark or a ring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Glyph {
    pub(crate) icon: Icon,
    pub(crate) mark: Option<Mark>,
    /// A progress ring: `Some(share)` filled to that share, `None` a turning
    /// arc while the share is unknown.
    pub(crate) ring: Option<Option<f32>>,
    /// Whether the glyph, or the ring's arc, turns. Never when the desktop
    /// asks for reduced motion.
    pub(crate) turning: bool,
}

/// The glyph of each state, as US-017 lists them.
pub(crate) fn glyph_of(state: &UpdateState, reduce_motion: bool) -> Glyph {
    let still = |icon| Glyph {
        icon,
        mark: None,
        ring: None,
        turning: false,
    };
    match state {
        UpdateState::Checking => Glyph {
            turning: !reduce_motion,
            ..still(Icon::Refresh)
        },
        UpdateState::Available { .. }
        | UpdateState::Failed {
            step: Step::Download,
            ..
        } => Glyph {
            mark: Some(Mark::Dot),
            ..still(Icon::Download)
        },
        UpdateState::Downloading { percent, .. } | UpdateState::Installing { percent, .. } => {
            Glyph {
                ring: Some(percent.map(|percent| f32::from(percent.min(100)) / 100.0)),
                turning: percent.is_none() && !reduce_motion,
                ..still(Icon::Download)
            }
        }
        UpdateState::Ready { .. }
        | UpdateState::RestartNeeded
        | UpdateState::Failed {
            step: Step::Install,
            ..
        } => Glyph {
            mark: Some(Mark::Badge),
            ..still(Icon::RotateClockwise)
        },
        UpdateState::Idle
        | UpdateState::UpToDate { .. }
        | UpdateState::Unavailable { .. }
        | UpdateState::Failed {
            step: Step::Check, ..
        } => still(Icon::Refresh),
    }
}

/// Draws a [`Glyph`].
fn update_glyph(state: &UpdateState, motion: &Motion) -> gpui::AnyElement {
    let glyph = glyph_of(state, motion.reduce());
    let svg = icon(glyph.icon, RAIL_BUTTON_GLYPH, color::TEXT_MUTED.hsla()).flex_none();
    if let Some(share) = glyph.ring {
        // The ring spans the whole button, past the glyph's own box.
        let inset = (RAIL_BUTTON_GLYPH - RAIL_BUTTON) / 2.0;
        return div()
            .relative()
            .flex_none()
            .size(RAIL_BUTTON_GLYPH)
            .child(svg)
            .child(
                div()
                    .absolute()
                    .top(inset)
                    .left(inset)
                    .size(RAIL_BUTTON)
                    .debug_selector(|| "update-ring".to_owned())
                    .child(ring(share, !glyph.turning)),
            )
            .into_any_element();
    }
    if let Some(mark) = glyph.mark {
        return with_mark(svg, mark);
    }
    if glyph.turning {
        return svg
            .with_animation(
                "update-checking",
                Animation::new(UPDATE_SPIN).repeat(),
                |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
            )
            .into_any_element();
    }
    svg.into_any_element()
}

/// Which mark rides a glyph's corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    /// Top-right: something to download.
    Dot,
    /// Bottom-right: a restart finishes the update.
    Badge,
}

fn with_mark(glyph: gpui::Svg, mark: Mark) -> gpui::AnyElement {
    let corner = match mark {
        Mark::Dot => div()
            .absolute()
            .top(-UPDATE_DOT_SIZE / 2.0 + px(2.0))
            .right(-UPDATE_DOT_SIZE / 2.0 + px(2.0))
            .size(UPDATE_DOT_SIZE)
            .rounded_full()
            .bg(color::UPDATE_DOT.hsla())
            .debug_selector(|| "update-dot".to_owned()),
        Mark::Badge => div()
            .absolute()
            .bottom(-UPDATE_BADGE_SIZE / 2.0 + px(2.0))
            .right(-UPDATE_BADGE_SIZE / 2.0 + px(2.0))
            .size(UPDATE_BADGE_SIZE)
            .rounded_full()
            .bg(color::UPDATE_BADGE.hsla())
            .flex()
            .items_center()
            .justify_center()
            .debug_selector(|| "update-badge".to_owned())
            .child(icon(Icon::Check, UPDATE_BADGE_GLYPH, color::RAIL.hsla())),
    };
    div()
        .relative()
        .flex_none()
        .size(RAIL_BUTTON_GLYPH)
        .child(glyph.size(RAIL_BUTTON_GLYPH))
        .child(corner)
        .into_any_element()
}

/// A ring at the button's size: filled to `fraction`, or a quarter arc that
/// turns while the share is unknown (still when motion is reduced).
fn ring(fraction: Option<f32>, still: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let center = point(
                bounds.origin.x + bounds.size.width / 2.0,
                bounds.origin.y + bounds.size.height / 2.0,
            );
            let radius = bounds.size.width.min(bounds.size.height) / 2.0 - UPDATE_RING_INSET;
            arc(
                window,
                center,
                radius,
                0.0,
                1.0,
                color::TEXT.alpha(color::UPDATE_RING_TRACK),
            );
            let fill = color::UPDATE_RING.hsla();
            match fraction {
                Some(fraction) if fraction > 0.0 => {
                    arc(window, center, radius, 0.0, fraction, fill)
                }
                Some(_) => {}
                None => {
                    let start = if still {
                        0.0
                    } else {
                        window.request_animation_frame();
                        spin_phase()
                    };
                    arc(window, center, radius, start, start + 0.25, fill);
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Where a turning arc starts now, as a share of a turn.
fn spin_phase() -> f32 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    let period = UPDATE_SPIN.as_millis().max(1);
    (now.as_millis() % period) as f32 / period as f32
}

/// A stroke from `from` to `to`, in shares of a turn clockwise from twelve
/// o'clock.
fn arc(
    window: &mut Window,
    center: gpui::Point<Pixels>,
    radius: Pixels,
    from: f32,
    to: f32,
    color: gpui::Hsla,
) {
    let steps = (((to - from) * 120.0).ceil() as usize).max(2);
    let mut builder = PathBuilder::stroke(UPDATE_RING_STROKE);
    for step in 0..=steps {
        let share = from + (to - from) * step as f32 / steps as f32;
        let angle = share * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let at = point(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        );
        if step == 0 {
            builder.move_to(at);
        } else {
            builder.line_to(at);
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

#[cfg(test)]
mod tests;
