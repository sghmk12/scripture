//! The application shell: panels, shortcuts, loader polling, persistence and the
//! startup measurement (`scripture/desktop/app-state.md`, `ux.md`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Key, KeyboardShortcut, Modifiers, PointerButton, RichText, ViewportCommand,
};
use serde::{Deserialize, Serialize};

use crate::loader::{LoaderHandle, Request, Response};
use crate::sets::{SetsLoader, SetsRequest, SetsRunner, SetsStatus};
use crate::state::{AppState, BlobState, LoadStatus, Mode, QuickOpenState, ToastKind};
use crate::theme;
use crate::views::changes::ChangesState;
use crate::views::entity::DocsState;
use crate::views::graph::GraphState;
use crate::views::{self, Action};

const STORAGE_KEY: &str = "scripture-desktop";
const MAX_RECENT: usize = 10;

/// Opens a file (absolute path, optional line). The default uses the editor
/// template, else the OS handler; tests inject a recorder.
pub type Opener = Arc<dyn Fn(&Path, Option<u32>) + Send + Sync>;

/// How the app was launched.
#[derive(Clone)]
pub struct StartOptions {
    /// A spec root, any directory inside a repository, or `None` for the start screen.
    pub path: Option<PathBuf>,
    /// Print time-to-first-frame and the repaint count over 2 s, then exit.
    pub measure_startup: bool,
    /// Process start, for `--measure-startup`.
    pub started: Instant,
    /// Watch the spec root for changes.
    pub watch: bool,
    /// Overrides how files are opened (for tests).
    pub opener: Option<Opener>,
    /// Overrides how `scripture sets` is run (for tests); `None` runs the installed CLI.
    pub sets_runner: Option<SetsRunner>,
}

impl Default for StartOptions {
    fn default() -> Self {
        StartOptions {
            path: None,
            measure_startup: false,
            started: Instant::now(),
            watch: true,
            opener: None,
            sets_runner: None,
        }
    }
}

/// State persisted in the platform app-data directory (never in the repository).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Persisted {
    recent: Vec<PathBuf>,
    /// Editor command template (`{path}`, `{line}`); `None` = auto-detect.
    editor: Option<String>,
    /// Expanded sidebar rows per spec root.
    expanded: BTreeMap<String, Vec<String>>,
}

struct Measure {
    started: Instant,
    first_frame: Option<Instant>,
    loaded: Option<(Instant, Duration, usize)>,
    frames_after_first: u32,
    idle_frames: u32,
    last_activity: Instant,
    done: bool,
}

const MEASURE_WINDOW: Duration = Duration::from_secs(2);
/// Frames this long after the last input, reply or animation count as idle repaints.
const IDLE_AFTER: Duration = Duration::from_millis(500);

pub struct ScriptureApp {
    state: AppState,
    loader: LoaderHandle,
    persisted: Persisted,
    docs: DocsState,
    changes: ChangesState,
    graph: GraphState,
    measure: Option<Measure>,
    watcher_failed: bool,
    frames: u64,
    title: String,
    /// `SCRIPTURE_DEBUG_REPAINT=1`: log why each frame was painted.
    debug_repaint: bool,
    opener: Option<Opener>,
    /// Change sets and merge status for the Changes view (`scripture sets`).
    sets: SetsLoader,
}

impl ScriptureApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: StartOptions) -> Self {
        let persisted: Persisted = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();
        Self::with_context(&cc.egui_ctx, persisted, opts)
    }

    fn with_context(ctx: &egui::Context, persisted: Persisted, opts: StartOptions) -> Self {
        theme::install(ctx);
        let loader = LoaderHandle::spawn(ctx.clone(), opts.watch);
        let runner = opts
            .sets_runner
            .clone()
            .unwrap_or_else(crate::sets::default_runner);
        let sets = SetsLoader::new(ctx.clone(), runner);
        let mut state = AppState::default();
        if let Some(path) = &opts.path {
            state.load = LoadStatus::Loading(path.clone());
            loader.send(Request::Open(path.clone()));
        }
        let measure = opts.measure_startup.then_some(Measure {
            started: opts.started,
            first_frame: None,
            loaded: None,
            frames_after_first: 0,
            idle_frames: 0,
            last_activity: opts.started,
            done: false,
        });
        ScriptureApp {
            state,
            loader,
            persisted,
            docs: DocsState::default(),
            changes: ChangesState::default(),
            graph: GraphState::default(),
            measure,
            watcher_failed: false,
            frames: 0,
            title: String::new(),
            debug_repaint: std::env::var_os("SCRIPTURE_DEBUG_REPAINT").is_some(),
            opener: opts.opener,
            sets,
        }
    }

    /// Read access for tests and tooling.
    pub fn state(&self) -> &AppState {
        &self.state
    }

    pub fn has_snapshot(&self) -> bool {
        self.state.snapshot.is_some()
    }

    /// Number of UI frames rendered so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn graph_animating(&self) -> bool {
        self.graph.is_animating()
    }

    /// Where the graph drew a node last frame (screen coordinates).
    pub fn graph_node_rect(&self, id: &str) -> Option<egui::Rect> {
        self.graph.node_rect(id)
    }

    /// The node selected in Graph mode.
    pub fn graph_selection(&self) -> Option<&scripture_core::EntityId> {
        self.graph.selected.as_ref()
    }

    /// What the Changes view knows about change sets and their merge status.
    pub fn sets_status(&self) -> &SetsStatus {
        self.sets.status()
    }

    /// How many times `scripture sets` has been started.
    pub fn sets_runs(&self) -> u64 {
        self.sets.runs()
    }

    /// Navigates to an entity (as a link click would).
    pub fn navigate(&mut self, id: &str, anchor: Option<&str>) {
        self.state.navigate(id.into(), anchor.map(str::to_string));
    }

    /// Opens a workspace (spec root or any directory inside a repository).
    pub fn open(&mut self, path: PathBuf) {
        self.state.load = LoadStatus::Loading(path.clone());
        self.loader.send(Request::Open(path));
    }

    /// The configured editor template; `None` means auto-detect (off the UI thread).
    fn editor_template(&self) -> Option<String> {
        self.persisted
            .editor
            .clone()
            .filter(|t| !t.trim().is_empty())
    }

    /// Applies loader replies. Returns true when anything arrived.
    fn poll_loader(&mut self, ctx: &egui::Context) -> bool {
        let mut any = false;
        while let Some(resp) = self.loader.try_recv() {
            any = true;
            match resp {
                Response::Opened { spec_root } => {
                    self.persisted.recent.retain(|p| p != &spec_root);
                    self.persisted.recent.insert(0, spec_root.clone());
                    self.persisted.recent.truncate(MAX_RECENT);
                    self.state.load = LoadStatus::Loading(spec_root);
                    self.watcher_failed = false;
                }
                Response::Snapshot(snap) => {
                    if let Some(m) = &mut self.measure
                        && m.loaded.is_none()
                    {
                        m.loaded =
                            Some((Instant::now(), snap.build_time, snap.ws.entities().len()));
                    }
                    let root_key = snap.ws.roots.spec_root.display().to_string();
                    let sets_request = SetsRequest::for_snapshot(&snap);
                    self.state.apply_snapshot(snap);
                    if self.state.workspace_changed {
                        self.sets.open(sets_request);
                        self.graph.reset_workspace();
                        self.docs = DocsState::default();
                        self.changes = ChangesState::default();
                        if let Some(saved) = self.persisted.expanded.get(&root_key) {
                            self.state
                                .sidebar
                                .expanded
                                .extend(saved.iter().map(|s| s.as_str().into()));
                        }
                    } else {
                        // A rebuild (watcher or explicit reload): re-check only if due.
                        self.sets.rebuilt();
                    }
                    if let Some(snap) = &self.state.snapshot {
                        self.docs.retain_current(snap);
                    }
                }
                Response::LoadFailed { path, error } => {
                    if self
                        .state
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| s.ws.roots.spec_root == path)
                    {
                        self.state.load = LoadStatus::Idle;
                        self.state
                            .toast(ToastKind::Error, format!("Reload failed: {error}"));
                    } else {
                        self.state.load = LoadStatus::Failed { path, error };
                    }
                }
                Response::Blob(d, text) => {
                    self.state.blob_cache.insert(d, BlobState::Ready(text));
                }
                Response::WatcherFailed(e) => {
                    self.watcher_failed = true;
                    self.state.toast(
                        ToastKind::Warning,
                        format!("{e}. Use ⟳ to reload manually."),
                    );
                }
                Response::Font(font, bytes) => theme::add_fallback_font(ctx, font, bytes),
            }
        }
        any
    }

    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let cmd = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        let alt = |k| KeyboardShortcut::new(Modifiers::ALT, k);
        ctx.input_mut(|i| {
            if i.consume_shortcut(&cmd(Key::P)) {
                actions.push(Action::OpenQuick);
            }
            if i.consume_shortcut(&cmd(Key::OpenBracket))
                || i.consume_shortcut(&alt(Key::ArrowLeft))
            {
                actions.push(Action::Back);
            }
            if i.consume_shortcut(&cmd(Key::CloseBracket))
                || i.consume_shortcut(&alt(Key::ArrowRight))
            {
                actions.push(Action::Forward);
            }
            if i.consume_shortcut(&cmd(Key::R)) || i.consume_key(Modifiers::NONE, Key::F5) {
                actions.push(Action::Reload);
            }
            if i.pointer.button_pressed(PointerButton::Extra1) {
                actions.push(Action::Back);
            }
            if i.pointer.button_pressed(PointerButton::Extra2) {
                actions.push(Action::Forward);
            }
            for (k, m) in [
                (Key::Num1, Mode::Docs),
                (Key::Num2, Mode::Graph),
                (Key::Num3, Mode::Changes),
            ] {
                if i.consume_shortcut(&cmd(k)) {
                    actions.push(Action::SetMode(m));
                }
            }
        });
    }

    fn apply(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::Navigate(id, anchor) => self.state.navigate(id, anchor),
                Action::OpenRepoPath { repo_path, line } => {
                    if let Some(snap) = &self.state.snapshot {
                        let path = snap.ws.roots.repo_root.join(&repo_path);
                        match &self.opener {
                            Some(open) => open(&path, line),
                            None => {
                                let template = self.editor_template();
                                crate::links::open_path(template, path, line);
                            }
                        }
                    }
                }
                Action::Toast(kind, text) => self.state.toast(kind, text),
                Action::Back => {
                    self.state.back();
                }
                Action::Forward => {
                    self.state.forward();
                }
                Action::Reload => {
                    if self.state.snapshot.is_some() {
                        self.loader.send(Request::Reload);
                        self.sets.explicit_reload();
                    }
                }
                Action::SetMode(m) => {
                    if m == Mode::Graph && self.state.mode != Mode::Graph {
                        // The graph opens on the entity being read.
                        self.graph.selected = self.state.current_id().cloned();
                    }
                    self.state.mode = m;
                }
                Action::OpenQuick => {
                    if self.state.snapshot.is_some() {
                        self.state.quick_open = Some(QuickOpenState::default());
                    }
                }
                Action::ToggleDiagnostics => {
                    self.state.diagnostics_open = !self.state.diagnostics_open
                }
                Action::SelectChange(id) => {
                    self.state.selected_change = Some(id);
                    self.state.mode = Mode::Changes;
                }
                Action::GraphSelect(_) => {}
                Action::OpenWorkspace(p) => self.open(p),
                Action::PickFolder => {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("Open a Scripture workspace")
                        .pick_folder()
                    {
                        self.open(p);
                    }
                }
                Action::CloseWorkspace => {
                    self.save_expanded();
                    self.state = AppState::default();
                    self.graph.reset_workspace();
                    self.docs = DocsState::default();
                    self.sets.close();
                }
            }
        }
    }

    fn save_expanded(&mut self) {
        if let Some(snap) = &self.state.snapshot {
            let key = snap.ws.roots.spec_root.display().to_string();
            let v: Vec<String> = self
                .state
                .sidebar
                .expanded
                .iter()
                .map(|i| i.to_string())
                .collect();
            self.persisted.expanded.insert(key, v);
        }
    }

    fn measure_frame(&mut self, ctx: &egui::Context, activity: bool) {
        let Some(m) = &mut self.measure else { return };
        if m.done {
            return;
        }
        let now = Instant::now();
        let Some(first) = m.first_frame else {
            m.first_frame = Some(now);
            m.last_activity = now;
            ctx.request_repaint_after(MEASURE_WINDOW);
            return;
        };
        let elapsed = now.duration_since(first);
        // egui fires delayed repaints up to a frame early; don't chase the deadline.
        if elapsed + Duration::from_millis(30) >= MEASURE_WINDOW {
            m.done = true;
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            println!("scripture-desktop --measure-startup");
            println!(
                "  first frame:      {:.1} ms",
                ms(first.duration_since(m.started))
            );
            match m.loaded {
                Some((t, build, n)) => println!(
                    "  workspace shown:  {:.1} ms (snapshot build {:.1} ms, {n} entities)",
                    ms(t.duration_since(m.started)),
                    ms(build)
                ),
                None => println!("  workspace shown:  not loaded within the window"),
            }
            println!(
                "  repaints in 2 s:  {} after the first frame",
                m.frames_after_first
            );
            println!(
                "  idle repaints:    {} (frames > 500 ms after the last input/reply/animation)",
                m.idle_frames
            );
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        m.frames_after_first += 1;
        if activity {
            m.last_activity = now;
        } else if now.duration_since(m.last_activity) > IDLE_AFTER {
            m.idle_frames += 1;
        }
        // Make sure the window's final frame happens.
        ctx.request_repaint_after(MEASURE_WINDOW.saturating_sub(elapsed));
    }

    /// Builds the whole UI for one frame.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.frames += 1;
        let ctx = ui.ctx().clone();
        if self.debug_repaint {
            let events = ctx.input(|i| i.events.len());
            eprintln!(
                "frame {} events={events} causes={:?}",
                self.frames,
                ctx.repaint_causes()
            );
        }
        // Not `||`: both must be polled every frame.
        let arrived = self.poll_loader(&ctx) | self.sets.poll();
        let had_input = ctx.input(|i| !i.events.is_empty() || i.pointer.any_down());
        let mut actions = Vec::new();
        self.shortcuts(&ctx, &mut actions);
        if let Some(req) = self.state.scroll_request.take() {
            self.docs.request_scroll(req);
        }
        self.update_title(&ctx);

        if self.state.snapshot.is_none() {
            self.start_screen(ui, &mut actions);
        } else {
            self.workspace_ui(ui, &mut actions);
        }
        self.intercept_broken_links(&ctx, &mut actions);
        self.apply(actions);
        if let Some(req) = self.state.scroll_request.take() {
            self.docs.request_scroll(req);
            ctx.request_repaint();
        }
        let animating = self.graph.is_animating() && self.state.mode == Mode::Graph;
        self.measure_frame(&ctx, arrived || had_input || animating);
    }

    /// Broken links render with their reason as the destination (so egui shows it as
    /// the tooltip). Clicking one must do nothing but explain: drop the open-URL
    /// command and show a toast instead.
    fn intercept_broken_links(&self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let prefix = crate::links::BROKEN_PREFIX;
        ctx.output_mut(|o| {
            o.commands.retain(|c| match c {
                egui::OutputCommand::OpenUrl(u) if u.url.starts_with(prefix) => {
                    actions.push(Action::Toast(ToastKind::Warning, u.url.clone()));
                    false
                }
                _ => true,
            });
        });
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match &self.state.snapshot {
            Some(s) => format!("{} — Scripture", s.name()),
            None => "Scripture".to_string(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn start_screen(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space((ui.available_height() * 0.18).max(24.0));
            ui.vertical_centered(|ui| {
                ui.set_max_width(460.0);
                ui.label(RichText::new("Scripture").size(30.0).strong());
                ui.weak("Read and navigate a Scripture workspace.");
                ui.add_space(18.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("Open folder…").size(15.0))
                            .min_size(egui::vec2(160.0, 30.0)),
                    )
                    .clicked()
                {
                    actions.push(Action::PickFolder);
                }
                ui.add_space(10.0);
                match &self.state.load {
                    LoadStatus::Loading(p) => {
                        // Static text: a spinner would repaint continuously.
                        ui.weak(format!("Loading {}…", p.display()));
                    }
                    LoadStatus::Failed { path, error } => {
                        let dark = ui.visuals().dark_mode;
                        ui.label(
                            RichText::new(format!("Could not open {}", path.display()))
                                .color(theme::error_color(dark)),
                        );
                        ui.weak(error);
                    }
                    LoadStatus::Idle => {}
                }
                if !self.persisted.recent.is_empty() {
                    ui.add_space(18.0);
                    views::section_label(ui, "RECENT WORKSPACES");
                    ui.add_space(4.0);
                    let mut remove = None;
                    for (i, p) in self.persisted.recent.iter().enumerate() {
                        let resp = ui.add(egui::Button::new(p.display().to_string()).frame(false));
                        if resp.clicked() {
                            actions.push(Action::OpenWorkspace(p.clone()));
                        }
                        resp.context_menu(|ui| {
                            if ui.button("Remove from list").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        self.persisted.recent.remove(i);
                    }
                }
            });
        });
    }

    fn workspace_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let snap = self.state.snapshot.clone().expect("snapshot");
        let ctx = ui.ctx().clone();
        let dark = ui.visuals().dark_mode;

        egui::Panel::top("top-bar").show(ui, |ui| {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                let can_back = self.state.nav.as_ref().is_some_and(|n| n.can_back());
                let can_fwd = self.state.nav.as_ref().is_some_and(|n| n.can_forward());
                let back_tip = if cfg!(target_os = "macos") { "Back (⌘[)" } else { "Back (Alt+Left)" };
                let fwd_tip = if cfg!(target_os = "macos") { "Forward (⌘])" } else { "Forward (Alt+Right)" };
                if ui.add_enabled(can_back, egui::Button::new("⏴").min_size(egui::vec2(26.0, 22.0))).on_hover_text(back_tip).clicked() {
                    actions.push(Action::Back);
                }
                if ui.add_enabled(can_fwd, egui::Button::new("⏵").min_size(egui::vec2(26.0, 22.0))).on_hover_text(fwd_tip).clicked() {
                    actions.push(Action::Forward);
                }
                ui.add_space(6.0);
                ui.label(RichText::new(snap.name()).strong()).on_hover_text(snap.ws.roots.spec_root.display().to_string());
                ui.add_space(10.0);
                ui.separator();
                let n = snap.status.changes.len();
                for (m, label) in [(Mode::Docs, "Docs".to_string()), (Mode::Graph, "Graph".to_string()), (Mode::Changes, format!("Changes ({n})"))] {
                    if ui.selectable_label(self.state.mode == m, label).clicked() {
                        actions.push(Action::SetMode(m));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut editor = self.persisted.editor.clone().unwrap_or_default();
                    ui.menu_button("⚙", |ui| {
                        ui.set_min_width(320.0);
                        ui.label("Editor command for file links");
                        let hint = "auto: `code -g {path}:{line}` if on PATH, else the OS handler";
                        if ui.add(egui::TextEdit::singleline(&mut editor).hint_text(hint).desired_width(f32::INFINITY)).changed() {
                            self.persisted.editor = Some(editor.clone()).filter(|e| !e.trim().is_empty());
                        }
                        ui.weak("Use {path} and {line}, e.g. `code -g {path}:{line}`. Empty: auto-detect.");
                        ui.separator();
                        if ui.button("Close workspace").clicked() {
                            actions.push(Action::CloseWorkspace);
                            ui.close();
                        }
                    });
                    if ui.button("⟳").on_hover_text("Reload (⌘R / F5)").clicked() {
                        actions.push(Action::Reload);
                    }
                    let quick = if cfg!(target_os = "macos") { "Go to…  ⌘P" } else { "Go to…  Ctrl+P" };
                    if ui.button(quick).clicked() {
                        actions.push(Action::OpenQuick);
                    }
                });
            });
            ui.add_space(2.0);
        });

        egui::Panel::bottom("status-bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if views::diagnostics::summary_button(ui, &snap, self.state.diagnostics_open) {
                    actions.push(Action::ToggleDiagnostics);
                }
                ui.separator();
                let n = snap.status.changes.len();
                let pending = if snap.lock_error.is_some() {
                    RichText::new("lock unreadable").color(theme::error_color(dark))
                } else {
                    RichText::new(format!("{n} pending")).color(if n > 0 {
                        theme::info_color(dark)
                    } else {
                        ui.visuals().weak_text_color()
                    })
                };
                if ui
                    .add(egui::Button::new(pending.small()).frame(false))
                    .on_hover_text("Show pending changes")
                    .clicked()
                {
                    actions.push(Action::SetMode(Mode::Changes));
                }
                if self.watcher_failed {
                    ui.separator();
                    ui.label(
                        RichText::new("not watching")
                            .small()
                            .color(theme::warning_color(dark)),
                    );
                }
                if matches!(self.state.load, LoadStatus::Loading(_)) {
                    ui.weak("loading…");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.toasts(ui);
                });
            });
        });

        if self.state.diagnostics_open {
            egui::Panel::bottom("diagnostics-panel")
                .resizable(true)
                .default_size(220.0)
                .min_size(90.0)
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    views::diagnostics::panel(ui, &snap, &mut self.state.severity_filter, actions);
                });
        }

        let current = self.state.current_id().cloned();
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(270.0)
            .min_size(170.0)
            .show(ui, |ui| {
                views::sidebar::show(
                    ui,
                    &snap,
                    current.as_ref(),
                    &mut self.state.sidebar,
                    actions,
                );
            });

        let content_frame = egui::Frame::central_panel(ui.style())
            .fill(theme::content_bg(ui))
            .inner_margin(0);
        egui::CentralPanel::default()
            .frame(content_frame)
            .show(ui, |ui| match self.state.mode {
                Mode::Docs => match self.state.current().cloned() {
                    Some(loc) => views::entity::show(ui, &snap, &loc, &mut self.docs, actions),
                    None => {
                        ui.centered_and_justified(|ui| {
                            ui.weak("This workspace has no entities yet.")
                        });
                    }
                },
                Mode::Graph => {
                    egui::Frame::new().inner_margin(8).show(ui, |ui| {
                        views::graph::show(ui, &snap, current.as_ref(), &mut self.graph, actions);
                    });
                }
                Mode::Changes => {
                    let mut requests = Vec::new();
                    views::changes::show(
                        ui,
                        &snap,
                        self.state.selected_change.as_ref(),
                        &self.state.blob_cache,
                        self.sets.status(),
                        &mut self.changes,
                        actions,
                        &mut requests,
                    );
                    for d in requests {
                        self.state.blob_cache.insert(d, BlobState::Requested);
                        self.loader.send(Request::Blob(d));
                    }
                }
            });

        if let Some(mut qs) = self.state.quick_open.take()
            && views::quick_open::show(&ctx, &snap.ws, &mut qs, actions)
        {
            self.state.quick_open = Some(qs);
        }
    }

    fn toasts(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        let dark = ui.visuals().dark_mode;
        self.state
            .toasts
            .retain(|t| t.shown_at.is_none_or(|s| now - s < t.ttl));
        let mut next_expiry: Option<f64> = None;
        for t in self.state.toasts.iter_mut().rev() {
            let shown = *t.shown_at.get_or_insert(now);
            let remaining = t.ttl - (now - shown);
            next_expiry = Some(next_expiry.map_or(remaining, |n: f64| n.min(remaining)));
            let color = match t.kind {
                ToastKind::Info => ui.visuals().text_color(),
                ToastKind::Warning => theme::warning_color(dark),
                ToastKind::Error => theme::error_color(dark),
            };
            ui.label(RichText::new(&t.text).small().color(color));
        }
        if let Some(s) = next_expiry {
            // One delayed repaint to clear the toast; no continuous repaint.
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(s.max(0.05)));
        }
    }
}

impl eframe::App for ScriptureApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ScriptureApp::ui(self, ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_expanded();
        eframe::set_value(storage, STORAGE_KEY, &self.persisted);
    }
}
