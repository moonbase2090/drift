use lunatui::{render_once, run, App, ControlFlow, RunOptions};
use lunatui_core::{clip_display_prefix, width, ClusterTable, Grid, Rect, Style};
use lunatui_runtime::keymap::{Command, KeyChord, Keymap};
use lunatui_term::{Event, KeyCode, KeyKind, Modifiers, MouseButton, MouseEvent, MouseKind};
use lunatui_theme::Token;
use lunatui_widgets::{KeyHintBar, RenderCx, Tree, TreeItem, TreeState, Widget};

use trigmark_core::{Action as ResolveAction, ScanReport};

use crate::commands::Context;
use crate::diff::DiffScreen;
use crate::differ::Differ;
use crate::historian::{Historian, UndoProposal};
use crate::history_screen::{HistoryAction, HistoryScreen};
use crate::outcome::{Outcome as ActionOutcome, Tone};
use crate::overlay::{Help, Outcome, Palette};
use crate::plan_dialog::{Decision, PlanDialog};
use crate::resolver::{Proposal, Resolver};
use crate::tree_screen::{Action, TreeScreen};
use crate::worker::{Note, WorkerHandle};

const QUIT: &str = "app.quit";
const RESCAN: &str = "app.rescan";
const SPIN: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

enum Phase {
    Idle,
    Scanning,
    Failed,
}

enum Pending {
    Resolve(Proposal),
    Undo(UndoProposal),
}

enum Overlay {
    Help(Help),
    Palette(Palette),
}

struct Modal {
    dialog: PlanDialog,
    pending: Pending,
}

pub struct Screen {
    splash: Option<crate::splash::Splash>,
    resume_input: bool,
    resolver: Option<Box<dyn Resolver>>,
    historian: Option<Box<dyn Historian>>,
    differ: Option<Box<dyn Differ>>,
    diff: Option<DiffScreen>,
    overlay: Option<Overlay>,
    history: Option<HistoryScreen>,
    modal: Option<Modal>,
    notice: Option<String>,
    outcome: Option<ActionOutcome>,
    review: Option<TreeScreen>,
    action: Option<Action>,
    keymap: Keymap,
    tree: TreeState,
    columns: u16,
    rows: u16,
    phase: Phase,
    report: Option<ScanReport>,
    spin: usize,
    kick: bool,
    worker: Option<WorkerHandle>,
    theme_watch: Option<crate::theme::ThemeWatch>,
    initial_theme: crate::theme::ThemeColors,
}

impl Screen {
    pub fn new() -> Self {
        Self::with_initial_theme(crate::theme::ThemeColors::load())
    }

    fn with_initial_theme(initial_theme: crate::theme::ThemeColors) -> Self {
        Self {
            splash: None,
            resume_input: false,
            resolver: None,
            historian: None,
            differ: None,
            diff: None,
            overlay: None,
            history: None,
            modal: None,
            notice: None,
            outcome: None,
            review: None,
            action: None,
            keymap: keymap(),
            tree: TreeState::new(Vec::new()),
            columns: 0,
            rows: 0,
            phase: Phase::Idle,
            report: None,
            spin: 0,
            kick: false,
            worker: None,
            theme_watch: None,
            initial_theme,
        }
    }

    pub fn with_worker(worker: WorkerHandle) -> Self {
        Self {
            kick: true,
            worker: Some(worker),
            ..Self::new()
        }
    }
}

impl Screen {
    pub fn with_resolver(mut self, resolver: Box<dyn Resolver>) -> Self {
        self.resolver = Some(resolver);
        self
    }

    pub fn with_differ(mut self, differ: Box<dyn Differ>) -> Self {
        self.differ = Some(differ);
        self
    }

    pub fn diff(&self) -> Option<&DiffScreen> {
        self.diff.as_ref()
    }

    pub fn with_historian(mut self, historian: Box<dyn Historian>) -> Self {
        self.historian = Some(historian);
        self
    }

    pub fn history(&self) -> Option<&HistoryScreen> {
        self.history.as_ref()
    }

    pub fn with_report(report: &ScanReport) -> Self {
        let mut screen = Self::new();
        screen.review = Some(TreeScreen::new(report));
        screen
    }

    pub fn failed(message: &str) -> Self {
        let mut screen = Self::new();
        screen.review = Some(TreeScreen::failed(message));
        screen
    }

    pub fn take_action(&mut self) -> Option<Action> {
        self.action.take()
    }

    pub fn review(&self) -> Option<&TreeScreen> {
        self.review.as_ref()
    }
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

pub fn keymap() -> Keymap {
    let mut map = Keymap::new();
    map.register(Command::new(QUIT, "Quit", QUIT_CHORDS));
    map.register(Command::new(RESCAN, "Rescan", RESCAN_CHORDS));
    map
}

const QUIT_CHORDS: &[KeyChord] = &[KeyChord::new(KeyCode::Char('q'), Modifiers::new())];
const RESCAN_CHORDS: &[KeyChord] = &[KeyChord::new(KeyCode::Char('r'), Modifiers::new())];

pub fn render_frame(width: u16, height: u16) -> (Grid, ClusterTable) {
    let mut screen = Screen::new();
    render_once(&mut screen, width, height)
}

pub fn frame_text(width: u16, height: u16) -> String {
    let (grid, clusters) = render_frame(width, height);
    grid.display_text(&clusters)
}

pub fn launch() -> std::io::Result<()> {
    launch_screen(Screen::new())
}

pub fn launch_with(report: &ScanReport) -> std::io::Result<()> {
    launch_screen(Screen::with_report(report))
}

pub fn launch_failed(message: &str) -> std::io::Result<()> {
    launch_screen(Screen::failed(message))
}

fn launch_screen(screen: Screen) -> std::io::Result<()> {
    screen.launch(false)
}

impl Screen {
    pub fn launch(mut self, splash: bool) -> std::io::Result<()> {
        let wake = self
            .worker
            .as_ref()
            .map(WorkerHandle::wake)
            .unwrap_or_else(crate::wake::Wake::new);
        crate::wake::arm(&wake)?;
        self.theme_watch = Some(crate::theme::ThemeWatch::start(wake)?);
        self.kick_scan();
        let (columns, rows) = terminal_size();
        let pixels = crate::wake::terminal().is_some()
            && lunatui_runtime::ModePolicy::Auto.with_env_override()
                != lunatui_runtime::ModePolicy::Cell
            && crate::wake::pause();
        self.resume_input = pixels;
        self.splash = splash.then(crate::splash::Splash::default);
        let result = run(self, RunOptions::new(columns, rows).pixels(pixels));
        if pixels {
            crate::wake::resume();
        }
        result
    }
}

pub fn launch_worker(worker: WorkerHandle) -> std::io::Result<()> {
    launch_screen(Screen::with_worker(worker))
}

pub fn launch_worker_with(
    worker: WorkerHandle,
    resolver: Box<dyn Resolver>,
    historian: Box<dyn Historian>,
    differ: Box<dyn Differ>,
) -> std::io::Result<()> {
    launch_screen(
        Screen::with_worker(worker)
            .with_resolver(resolver)
            .with_historian(historian)
            .with_differ(differ),
    )
}

pub fn quit_bounds(columns: u16, rows: u16) -> Option<Rect> {
    if columns == 0 || rows == 0 {
        return None;
    }
    let label = quit_label();
    let cells = u16::try_from(width(&label)).unwrap_or(u16::MAX);
    let hit_width = cells.min(columns);
    if hit_width == 0 {
        return None;
    }
    Some(Rect::new(0, rows - 1, hit_width, 1))
}

fn quit_label() -> String {
    let chord = QUIT_CHORDS[0];
    format!("[{chord}] Quit")
}

pub(crate) fn terminal_dimensions() -> (u16, u16) {
    terminal_size()
}

fn terminal_size() -> (u16, u16) {
    terminal_size::terminal_size()
        .map(|(columns, rows)| (columns.0, rows.0))
        .filter(|(columns, rows)| *columns > 0 && *rows > 0)
        .unwrap_or((80, 24))
}

fn regions(area: Rect) -> (Rect, Rect, Rect) {
    if area.height == 0 {
        let empty = Rect::new(area.x, area.y, area.width, 0);
        return (empty, empty, empty);
    }
    let header = Rect::new(area.x, area.y, area.width, 1);
    if area.height == 1 {
        let empty = Rect::new(area.x, area.y, 0, 0);
        return (header, empty, empty);
    }
    let hint = Rect::new(area.x, area.y + area.height - 1, area.width, 1);
    let tree = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
    (header, tree, hint)
}

fn contains(area: Rect, column: u16, row: u16) -> bool {
    column >= area.x
        && row >= area.y
        && column < area.x.saturating_add(area.width)
        && row < area.y.saturating_add(area.height)
}

impl Screen {
    fn apply_notes(&mut self) {
        while let Some(note) = self.worker.as_ref().and_then(WorkerHandle::try_recv) {
            self.apply_note(note);
        }
    }

    fn apply_note(&mut self, note: Note) {
        self.phase = match note {
            Note::Scanning => {
                if let Some(review) = self.review.as_mut() {
                    review.set_scanning();
                }
                Phase::Scanning
            }
            Note::Ready(report) => {
                match self.review.as_mut() {
                    Some(review) => review.replace_report(&report),
                    None => self.review = Some(TreeScreen::new(&report)),
                }
                if let Some(notice) = self.notice.take() {
                    self.review.as_mut().unwrap().set_notice(&notice);
                }
                self.review
                    .as_mut()
                    .unwrap()
                    .set_outcome(self.outcome.clone());
                self.report = Some(report);
                Phase::Idle
            }
            Note::Failed(message) => {
                match self.review.as_mut() {
                    Some(review) => review.set_error(&message),
                    None => self.review = Some(TreeScreen::failed(&message)),
                }
                self.review
                    .as_mut()
                    .unwrap()
                    .set_outcome(self.outcome.clone());
                Phase::Failed
            }
        };
        if !matches!(self.phase, Phase::Scanning) {
            self.spin = 0;
        }
        if matches!(self.phase, Phase::Scanning | Phase::Failed) {
            self.drop_modal();
        }
        if matches!(self.phase, Phase::Scanning) {
            self.refresh_tree();
        }
    }

    fn dispatch(&mut self, action: Action) {
        let (resolve, paths) = match action {
            Action::Keep(paths) => (ResolveAction::KeepMine, paths),
            Action::Take(paths) => (ResolveAction::TakeUpstream, paths),
            Action::Merge(paths) => (ResolveAction::Merge, paths),
            Action::Ignore(paths) => {
                self.ignore(&paths);
                return;
            }
            Action::History => {
                self.open_history();
                return;
            }
            Action::UndoLast => {
                self.undo_last();
                return;
            }
            Action::Open(path) => {
                self.open_diff(path);
                return;
            }
            Action::Help => {
                self.open_help();
                return;
            }
            Action::Palette => {
                self.open_palette();
                return;
            }
            other => {
                self.action = Some(other);
                return;
            }
        };
        self.clear_outcome();
        let Some(resolver) = self.resolver.as_mut() else {
            self.action = Some(match resolve {
                ResolveAction::KeepMine => Action::Keep(paths),
                ResolveAction::TakeUpstream => Action::Take(paths),
                _ => Action::Merge(paths),
            });
            return;
        };
        match resolver.propose(resolve, &paths) {
            Ok(proposal) if proposal.prepared.plan.is_some() => {
                if !proposal.skipped.is_empty() {
                    self.show(&format!("{} skipped", proposal.skipped.len()));
                }
                self.modal = Some(Modal {
                    dialog: PlanDialog::new(proposal.view.clone()),
                    pending: Pending::Resolve(proposal),
                });
            }
            Ok(proposal) => self.show_outcome(
                format!("NO CHANGES: {}", proposal.skipped.join("; ")),
                Tone::Cancelled,
            ),
            Err(message) => self.show_outcome(format!("NOT APPLIED: {message}"), Tone::Error),
        }
    }

    fn ignore(&mut self, paths: &[String]) {
        let Some(resolver) = self.resolver.as_mut() else {
            self.action = Some(Action::Ignore(paths.to_vec()));
            return;
        };
        match resolver.ignore(paths) {
            Ok(message) => {
                self.show(&message);
                self.request_rescan();
            }
            Err(message) => self.show(&format!("Not ignored: {message}")),
        }
    }

    fn open_diff(&mut self, path: String) {
        let Some(differ) = self.differ.as_mut() else {
            self.action = Some(Action::Open(path));
            return;
        };
        match differ
            .diff(&path)
            .and_then(|found| DiffScreen::from_file_diff(&found))
        {
            Ok(mut screen) => {
                screen.set_outcome(self.outcome.clone());
                self.diff = Some(screen);
            }
            Err(message) => self.show(&message),
        }
    }

    fn context(&self) -> Option<Context> {
        if self.diff.is_some() {
            Some(Context::Diff)
        } else if self.history.is_some() {
            Some(Context::History)
        } else if self.review.is_some() {
            Some(Context::Tree)
        } else {
            None
        }
    }

    pub fn help(&self) -> Option<&Help> {
        match self.overlay.as_ref() {
            Some(Overlay::Help(help)) => Some(help),
            _ => None,
        }
    }

    pub fn palette(&self) -> Option<&Palette> {
        match self.overlay.as_ref() {
            Some(Overlay::Palette(palette)) => Some(palette),
            _ => None,
        }
    }

    fn open_help(&mut self) {
        if let Some(context) = self.context() {
            self.overlay = Some(Overlay::Help(Help::new(context)));
        }
    }

    fn open_palette(&mut self) {
        if let Some(context) = self.context() {
            self.overlay = Some(Overlay::Palette(Palette::new(context)));
        }
    }

    fn update_overlay(&mut self, event: &Event) -> ControlFlow {
        let outcome = match self.overlay.as_mut() {
            Some(Overlay::Help(help)) => help.handle(event),
            Some(Overlay::Palette(palette)) => palette.handle(event),
            None => Outcome::Stay,
        };
        match outcome {
            Outcome::Stay => ControlFlow::Continue,
            Outcome::Close => {
                self.overlay = None;
                ControlFlow::Continue
            }
            Outcome::Run(pressed) => {
                self.overlay = None;
                self.update(&pressed)
            }
        }
    }

    fn update_diff(&mut self, event: &Event) {
        let pressed = match (event, self.diff.as_ref()) {
            (Event::Mouse(mouse), Some(diff)) => diff.hint_press(mouse),
            _ => None,
        };
        if let Some(pressed) = pressed {
            return self.update_diff(&pressed);
        }
        if let Event::Key(key) = event {
            if key.kind == KeyKind::Press {
                match key.code {
                    KeyCode::Char('?') => return self.open_help(),
                    KeyCode::Char(':') => return self.open_palette(),
                    KeyCode::Char('u') => return self.undo_last(),
                    _ => {}
                }
            }
        }
        let leaves = matches!(
            event,
            Event::Key(key) if key.kind == KeyKind::Press && key.code == KeyCode::Esc
        );
        let closes = match self.diff.as_mut() {
            Some(diff) if !leaves => diff.update(event) == ControlFlow::Break,
            _ => true,
        };
        if closes {
            self.diff = None;
            return;
        }
        if let Some(result) = self.diff.as_mut().and_then(DiffScreen::take_write) {
            match result {
                Ok(file) => self.propose_result(file),
                Err(message) => self.show_outcome(format!("NOT APPLIED: {message}"), Tone::Error),
            }
        }
    }

    fn propose_result(&mut self, file: crate::EditedFile) {
        self.clear_outcome();
        let outcome = self
            .resolver
            .as_mut()
            .map(|resolver| resolver.propose_result(&file));
        match outcome {
            Some(Ok(proposal)) if proposal.prepared.plan.is_some() => {
                self.modal = Some(Modal {
                    dialog: PlanDialog::new(proposal.view.clone()),
                    pending: Pending::Resolve(proposal),
                });
            }
            Some(Ok(proposal)) => self.show_outcome(
                format!("NO CHANGES: {}", proposal.skipped.join("; ")),
                Tone::Cancelled,
            ),
            Some(Err(message)) => self.show_outcome(format!("NOT APPLIED: {message}"), Tone::Error),
            None => self.show_outcome(
                "NOT APPLIED: writing is unavailable in this view.".to_string(),
                Tone::Error,
            ),
        }
    }

    fn clear_outcome(&mut self) {
        self.outcome = None;
        if let Some(review) = self.review.as_mut() {
            review.set_outcome(None);
        }
        if let Some(diff) = self.diff.as_mut() {
            diff.set_outcome(None);
        }
        if let Some(history) = self.history.as_mut() {
            history.set_outcome(None);
        }
    }

    fn show_outcome(&mut self, text: String, tone: Tone) {
        let outcome = ActionOutcome { text, tone };
        if let Some(review) = self.review.as_mut() {
            review.set_outcome(Some(outcome.clone()));
        }
        if let Some(diff) = self.diff.as_mut() {
            diff.set_outcome(Some(outcome.clone()));
        }
        if let Some(history) = self.history.as_mut() {
            history.set_outcome(Some(outcome.clone()));
        }
        self.outcome = Some(outcome);
    }

    fn show(&mut self, text: &str) {
        self.clear_outcome();
        if let Some(diff) = self.diff.as_mut() {
            diff.set_notice(text);
            return;
        }
        if let Some(history) = self.history.as_mut() {
            history.set_notice(text);
            return;
        }
        match self.review.as_mut() {
            Some(review) => review.set_notice(text),
            None => self.notice = Some(text.to_string()),
        }
    }

    fn open_history(&mut self) {
        let Some(historian) = self.historian.as_mut() else {
            self.action = Some(Action::History);
            return;
        };
        match historian.rows() {
            Ok(view) => {
                let mut history = HistoryScreen::new(view);
                history.set_outcome(self.outcome.clone());
                self.history = Some(history);
            }
            Err(message) => self.show(&message),
        }
    }

    fn refresh_history(&mut self) {
        let Some(historian) = self.historian.as_mut() else {
            return;
        };
        match historian.rows() {
            Ok(view) => {
                if let Some(history) = self.history.as_mut() {
                    history.replace(view);
                }
            }
            Err(message) => self.show(&message),
        }
    }

    fn update_history(&mut self, event: &Event) {
        let Some(action) = self
            .history
            .as_mut()
            .and_then(|history| history.handle(event))
        else {
            return;
        };
        match action {
            HistoryAction::Back => self.history = None,
            HistoryAction::Refresh => self.refresh_history(),
            HistoryAction::Undo { target, force } => self.propose_undo(&target, force),
            HistoryAction::Help => self.open_help(),
            HistoryAction::Palette => self.open_palette(),
        }
    }

    fn undo_last(&mut self) {
        if self.history.is_none() && matches!(self.phase, Phase::Scanning) {
            self.show_outcome(
                "NOT APPLIED: Scan in progress; try again when it finishes.".to_string(),
                Tone::Error,
            );
            return;
        }
        let Some(historian) = self.historian.as_mut() else {
            self.action = Some(Action::UndoLast);
            return;
        };
        match historian.rows() {
            Ok(view) => match view.rows.first().map(|row| row.id.clone()) {
                Some(id) => self.propose_undo(&id, false),
                None => self.show("Nothing to undo: no transaction has been written yet."),
            },
            Err(message) => self.show(&message),
        }
    }

    fn propose_undo(&mut self, target: &str, force: bool) {
        let Some(historian) = self.historian.as_mut() else {
            return;
        };
        match historian.propose(target, force) {
            Ok(proposal) if !proposal.view.files.is_empty() => {
                self.clear_outcome();
                let diverged = proposal.preview.diverged().len();
                if diverged > 0 && !force {
                    self.show(&format!(
                        "{diverged} file(s) changed since and stay as they are; U restores them too"
                    ));
                }
                self.modal = Some(Modal {
                    dialog: PlanDialog::new(proposal.view.clone()),
                    pending: Pending::Undo(proposal),
                });
            }
            Ok(proposal) => {
                let diverged = proposal.preview.diverged().len();
                if diverged > 0 {
                    self.show(&format!(
                        "{diverged} file(s) changed since; U restores them anyway"
                    ));
                } else {
                    self.show("Nothing to undo in that transaction.");
                }
            }
            Err(message) => self.show(&message),
        }
    }

    fn update_modal(&mut self, event: &Event) {
        let Some(decision) = self
            .modal
            .as_mut()
            .and_then(|modal| modal.dialog.handle(event))
        else {
            return;
        };
        let Some(modal) = self.modal.take() else {
            return;
        };
        match decision {
            Decision::Cancel => self.show_outcome(
                "NOT APPLIED: Cancelled. Nothing was written.".to_string(),
                Tone::Cancelled,
            ),
            Decision::Confirm => self.confirm(modal.pending),
        }
    }

    fn confirm(&mut self, pending: Pending) {
        match pending {
            Pending::Resolve(proposal) => {
                let outcome = self
                    .resolver
                    .as_mut()
                    .map(|resolver| resolver.apply(&proposal));
                match outcome {
                    Some(Ok(message)) => {
                        self.diff = None;
                        let label = if proposal.prepared.action == ResolveAction::KeepMine {
                            "RECORDED"
                        } else {
                            "APPLIED"
                        };
                        let files = proposal
                            .prepared
                            .plan
                            .as_ref()
                            .map(|plan| {
                                plan.files()
                                    .iter()
                                    .map(|file| file.path().as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_default();
                        self.show_outcome(
                            format!(
                                "{label}: {} — {files}. {message}",
                                proposal.prepared.action.label()
                            ),
                            Tone::Applied,
                        );
                        self.request_rescan();
                    }
                    Some(Err(message)) => {
                        self.show_outcome(message, Tone::Error);
                        self.request_rescan();
                    }
                    None => self.show_outcome(
                        "NOT APPLIED: no file writer is available.".to_string(),
                        Tone::Error,
                    ),
                }
            }
            Pending::Undo(proposal) => {
                let outcome = self
                    .historian
                    .as_mut()
                    .map(|historian| historian.apply(&proposal));
                match outcome {
                    Some(Ok(message)) => {
                        self.refresh_history();
                        self.show_outcome(format!("UNDONE: {message}"), Tone::Applied);
                        self.request_rescan();
                    }
                    Some(Err(message)) => {
                        self.refresh_history();
                        self.show_outcome(format!("UNDO FAILED: {message}"), Tone::Error);
                        self.request_rescan();
                    }
                    None => self
                        .show_outcome("UNDO FAILED: no history is attached.".into(), Tone::Error),
                }
            }
        }
    }

    fn kick_scan(&mut self) {
        if !self.kick {
            return;
        }
        self.kick = false;
        self.request_rescan();
    }

    fn request_rescan(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        worker.rescan();
        self.phase = Phase::Scanning;
        if let Some(review) = self.review.as_mut() {
            review.set_scanning();
        }
        self.refresh_tree();
    }

    fn drop_modal(&mut self) {
        if self.history.is_none() && self.modal.take().is_some() {
            self.notice =
                Some("A rescan started; the plan was cancelled. Nothing was written.".to_string());
        }
    }

    fn title(&self) -> String {
        match self.report.as_ref() {
            Some(report) if !report.package_version.is_empty() => {
                format!("Trigmark  {}", report.package_version)
            }
            _ => "Trigmark".to_string(),
        }
    }

    fn refresh_tree(&mut self) {
        let items = match self.phase {
            Phase::Idle => Vec::new(),
            Phase::Scanning => {
                let glyph = SPIN[self.spin % SPIN.len()];
                vec![TreeItem::leaf(format!("{glyph} scanning")).disabled()]
            }
            Phase::Failed => vec![TreeItem::leaf("scan failed").disabled()],
        };
        self.tree = TreeState::new(items);
    }
}

impl App for Screen {
    fn render_frame(&mut self, frame: &mut lunatui_runtime::RenderFrame<'_>, area: Rect) {
        let mode = frame.mode();
        let (grid, clusters, images) = frame.parts();
        let (colors, splash_step) = self.draw_base(grid, area, clusters);
        if let Some(step) = splash_step {
            if mode == lunatui_runtime::RenderMode::Graphite && step < crate::splash::BORDER_START {
                let mut cx = RenderCx::new(grid, clusters, &colors.chrome)
                    .image_sink(images)
                    .render_mode(mode);
                crate::splash::pixel_wordmark(&mut cx, area, &colors, step);
            }
            return;
        }
        if mode != lunatui_runtime::RenderMode::Graphite {
            self.render_overlays(grid, area, clusters, &colors);
            return;
        }
        if self.overlay.is_some() || self.modal.is_some() {
            let mut cx = RenderCx::new(grid, clusters, &colors.chrome)
                .image_sink(images)
                .render_mode(mode);
            let painted = match (&mut self.overlay, &mut self.modal) {
                (Some(Overlay::Help(help)), _) => help.render_graphite(area, &mut cx),
                (Some(Overlay::Palette(palette)), _) => palette.render_graphite(area, &mut cx),
                (None, Some(modal)) => modal.dialog.render_graphite(area, &mut cx),
                (None, None) => return,
            };
            if painted {
                crate::card::dim_text(grid, area);
            } else {
                self.render_overlays(grid, area, clusters, &colors);
            }
            return;
        }
        if self.history.is_some() {
            return;
        }
        let source = grid.clone();
        let glyphs = clusters.clone();
        let cells = crate::graphite::Cells {
            grid: &source,
            clusters: &glyphs,
        };
        crate::graphite::backdrop(grid, area, &colors.chrome);
        let mut cx = RenderCx::new(grid, clusters, &colors.chrome)
            .image_sink(images)
            .render_mode(mode);
        if let Some(diff) = &self.diff {
            diff.render_graphite(area, &mut cx, &cells);
        } else if let Some(tree) = &self.review {
            tree.render_graphite(area, &mut cx, &cells);
        }
    }

    fn token_palette(&self) -> Option<&[lunatui_core::Color]> {
        self.diff.as_ref().and_then(App::token_palette)
    }

    fn needs_animation_frames(&self) -> bool {
        self.splash.is_some() || matches!(self.phase, Phase::Scanning)
    }

    fn update(&mut self, event: &Event) -> ControlFlow {
        self.apply_notes();
        if self.splash.is_some() && matches!(event, Event::Key(_)) {
            let active = self.splash.take().is_some_and(|s| !s.finished());
            if active {
                return ControlFlow::Continue;
            }
        }
        if self.splash.is_some() {
            return ControlFlow::Continue;
        }
        if self.overlay.is_some() {
            return self.update_overlay(event);
        }
        if self.modal.is_some() {
            self.update_modal(event);
            return ControlFlow::Continue;
        }
        if self.diff.is_some() {
            self.update_diff(event);
            return ControlFlow::Continue;
        }
        if self.history.is_some() {
            self.update_history(event);
            return ControlFlow::Continue;
        }
        if self.review.is_some() {
            let action = self.review.as_mut().and_then(|review| review.handle(event));
            return match action {
                Some(Action::Quit) => ControlFlow::Break,
                Some(Action::Rescan) => {
                    self.request_rescan();
                    ControlFlow::Continue
                }
                Some(Action::Keep(_) | Action::Take(_) | Action::Merge(_) | Action::Ignore(_))
                    if matches!(self.phase, Phase::Scanning | Phase::Failed) =>
                {
                    self.show_outcome(
                        if matches!(self.phase, Phase::Failed) {
                            "NOT APPLIED: Scan failed; rescan successfully before writing."
                        } else {
                            "NOT APPLIED: Scan in progress; try again when it finishes."
                        }
                        .to_string(),
                        Tone::Error,
                    );
                    ControlFlow::Continue
                }
                Some(other) => {
                    self.dispatch(other);
                    ControlFlow::Continue
                }
                None => ControlFlow::Continue,
            };
        }
        if let Event::Mouse(mouse) = event {
            if mouse_quits(self.columns, self.rows, mouse) {
                return ControlFlow::Break;
            }
        }
        match self.keymap.dispatch(event) {
            Some(QUIT) => ControlFlow::Break,
            Some(RESCAN) => {
                self.request_rescan();
                ControlFlow::Continue
            }
            _ => ControlFlow::Continue,
        }
    }

    fn render(&mut self, grid: &mut Grid, area: Rect, clusters: &mut ClusterTable) {
        let (colors, splash_step) = self.draw_base(grid, area, clusters);
        if splash_step.is_none() {
            self.render_overlays(grid, area, clusters, &colors);
        }
    }
}

impl Screen {
    fn draw_base(
        &mut self,
        grid: &mut Grid,
        area: Rect,
        clusters: &mut ClusterTable,
    ) -> (crate::theme::ThemeColors, Option<u16>) {
        if std::mem::take(&mut self.resume_input) {
            crate::wake::resume();
        }
        let colors = self
            .theme_watch
            .as_mut()
            .map(|watch| watch.current())
            .unwrap_or(&self.initial_theme)
            .clone();
        self.render_base(grid, area, clusters, &colors);
        if let Some(splash) = self.splash.as_mut() {
            if let Some(frame) = splash.frame() {
                crate::splash::paint(
                    grid,
                    clusters,
                    &colors,
                    frame,
                    self.review.as_ref(),
                    self.report.as_ref(),
                );
                return (colors, Some(frame));
            }
            self.splash = None;
        }
        (colors, None)
    }

    fn render_overlays(
        &mut self,
        grid: &mut Grid,
        area: Rect,
        clusters: &mut ClusterTable,
        colors: &crate::theme::ThemeColors,
    ) {
        if let Some(modal) = self.modal.as_mut() {
            modal
                .dialog
                .render_themed(grid, area, clusters, &colors.chrome);
        }
        match self.overlay.as_mut() {
            Some(Overlay::Help(help)) => help.render_themed(grid, area, clusters, &colors.chrome),
            Some(Overlay::Palette(palette)) => {
                palette.render_themed(grid, area, clusters, &colors.chrome)
            }
            None => {}
        }
    }
}

impl Screen {
    fn render_base(
        &mut self,
        grid: &mut Grid,
        area: Rect,
        clusters: &mut ClusterTable,
        colors: &crate::theme::ThemeColors,
    ) {
        self.apply_notes();
        self.kick_scan();
        if let Some(diff) = self.diff.as_mut() {
            diff.set_palette(colors.diff);
            diff.render_themed(grid, area, clusters, &colors.chrome);
            return;
        }
        if let Some(history) = self.history.as_mut() {
            history.render_themed(grid, area, clusters, &colors.chrome);
            return;
        }
        if let Some(review) = self.review.as_mut() {
            review.render_themed(grid, area, clusters, &colors.chrome);
            return;
        }
        if matches!(self.phase, Phase::Scanning) {
            self.spin = self.spin.wrapping_add(1);
            self.refresh_tree();
        }
        self.columns = area.width;
        self.rows = area.height;
        let mut cx = RenderCx::new(grid, clusters, &colors.chrome);
        let text = Style::new()
            .fg(cx.token(Token::TextPrimary))
            .bg(cx.token(Token::Surface0));
        let accent = Style::new()
            .fg(cx.token(Token::Accent))
            .bg(cx.token(Token::Surface0));
        cx.fill(area, text, ' ');
        let (header, tree, hint) = regions(area);
        if header.width > 0 && header.height > 0 {
            let title = self.title();
            let shown = clip_display_prefix(&title, header.width);
            cx.put_str(header.x, header.y, shown, accent);
        }
        if tree.width > 0 && tree.height > 0 {
            Tree::new(&self.tree).render(tree, &mut cx);
        }
        if hint.width > 0 && hint.height > 0 {
            KeyHintBar::new(&self.keymap).render(hint, &mut cx);
        }
    }
}

fn mouse_quits(columns: u16, rows: u16, mouse: &MouseEvent) -> bool {
    if !matches!(mouse.kind, MouseKind::Down(MouseButton::Left)) {
        return false;
    }
    quit_bounds(columns, rows).is_some_and(|hit| contains(hit, mouse.column, mouse.row))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use lunatui::{render_once, App, ControlFlow};
    use lunatui_term::{KeyEvent, MouseEvent};
    use lunatui_test::styled_snapshot;
    use trigmark_fixtures::cpu_cost;

    use super::*;
    use crate::worker::Note;

    fn empty_report() -> ScanReport {
        ScanReport {
            package_version: String::new(),
            reviewed_version: None,
            entries: Vec::new(),
            backups: Vec::new(),
            ignored: 0,
        }
    }

    fn named_report(version: &str) -> ScanReport {
        ScanReport {
            package_version: version.to_string(),
            ..empty_report()
        }
    }

    const SIZES: [(u16, u16, &str); 3] =
        [(80, 24, "80x24"), (120, 36, "120x36"), (200, 60, "200x60")];

    #[test]
    fn every_screen_and_overlay_uses_the_lunatui_line_sets() {
        use lunatui_core::symbols::line;
        use std::collections::BTreeSet;
        let allowed: BTreeSet<char> = [line::NORMAL, line::ROUNDED, line::DOUBLE, line::THICK]
            .into_iter()
            .flat_map(|set| {
                [
                    set.vertical,
                    set.horizontal,
                    set.top_left,
                    set.top_right,
                    set.bottom_left,
                    set.bottom_right,
                ]
            })
            .flat_map(str::chars)
            .collect();
        let expected: std::collections::BTreeMap<String, Vec<String>> =
            serde_json::from_str(include_str!("../snapshots/borders.json")).unwrap();
        let surfaces = [
            "tree",
            "diff",
            "diff-two",
            "diff-scroll",
            "diff-active",
            "apply",
            "undo",
            "history",
            "help-tree",
            "help-diff",
            "help-history",
            "palette-tree",
            "palette-diff",
            "palette-history",
        ];
        let mut failures = Vec::new();
        let mut checked = BTreeSet::new();
        let capture = std::env::var_os("TRIGMARK_CAPTURE").is_some();
        let border_record = if std::env::var_os("TRIGMARK_BORDERS").is_some() {
            Some("TRIGMARK_BORDERS")
        } else if std::env::var_os("DRIFT_BORDERS").is_some() {
            Some("DRIFT_BORDERS")
        } else {
            capture.then_some("TRIGMARK_BORDERS")
        };
        for surface in surfaces {
            for (columns, rows) in [(20, 6), (80, 24), (120, 36), (200, 40)] {
                let context =
                    if surface.ends_with("history") || matches!(surface, "history" | "undo") {
                        Context::History
                    } else if surface.starts_with("diff") || surface.ends_with("diff") {
                        Context::Diff
                    } else {
                        Context::Tree
                    };
                let (mut screen, _) = watched(context);
                match surface {
                    "apply" => {
                        press(&mut screen, "jt");
                        assert!(screen.modal.is_some());
                    }
                    "undo" => {
                        enter(&mut screen);
                        assert!(screen.modal.is_some());
                    }
                    "diff-two" => {
                        screen.diff = Some(DiffScreen::without_base("mine\n", "theirs\n"));
                    }
                    "diff-scroll" | "diff-active" => {
                        let base: String = (0..100).map(|n| format!("line {n}\n")).collect();
                        let ours = base.replacen("line 1\n", "changed\n", 1);
                        screen.diff = Some(DiffScreen::new(&base, &ours, &base));
                    }
                    name if name.starts_with("help-") => {
                        press(&mut screen, "?");
                        assert!(screen.help().is_some());
                    }
                    name if name.starts_with("palette-") => {
                        press(&mut screen, ":");
                        assert!(screen.palette().is_some());
                    }
                    _ => {}
                }
                let _ = render_once(&mut screen, columns, rows);
                if surface == "diff-active" && columns >= 200 {
                    let x = screen.diff().unwrap().divider_x(0).unwrap();
                    screen.update(&Event::Mouse(MouseEvent::new(
                        MouseKind::Down(MouseButton::Left),
                        x,
                        4,
                    )));
                }
                let (grid, clusters) = render_once(&mut screen, columns, rows);
                let text = grid.display_text(&clusters);
                let key = format!("{surface}-{columns}x{rows}");
                let cells: Vec<Vec<char>> = text.lines().map(|row| row.chars().collect()).collect();
                let mut mask = Vec::new();
                for (y, row) in cells.iter().enumerate() {
                    let mut line_mask = String::new();
                    for (x, ch) in row.iter().copied().enumerate() {
                        if ('\u{2500}'..='\u{257f}').contains(&ch) {
                            if !allowed.contains(&ch) {
                                failures.push(format!("{key}: non-Lunatui border {ch} at {x},{y}"));
                            }
                            line_mask.push(ch);
                        } else {
                            line_mask.push(' ');
                        }
                        if ch == '|'
                            && y >= 2
                            && cells[y - 1].get(x) == Some(&'|')
                            && cells[y - 2].get(x) == Some(&'|')
                        {
                            failures.push(format!("{key}: ASCII vertical border at {x},{y}"));
                        }
                        if ch == '-' && x >= 2 && row[x - 1] == '-' && row[x - 2] == '-' {
                            failures.push(format!("{key}: ASCII horizontal border at {x},{y}"));
                        }
                    }
                    mask.push(line_mask.trim_end().to_string());
                }
                let mask = mask.join("\n");
                let expects_line = columns >= 80
                    && !surface.starts_with("help-")
                    && surface != "history"
                    && surface != "diff"
                    && (matches!(surface, "tree" | "apply" | "undo")
                        || surface.starts_with("palette-")
                        || columns >= 120);
                if expects_line && !mask.chars().any(|c| allowed.contains(&c)) {
                    failures.push(format!("{key}: expected a visible Lunatui border"));
                }
                if surface == "diff-active"
                    && columns >= 200
                    && !text.contains(line::THICK.vertical)
                    && !text.contains(line::THICK.horizontal)
                {
                    failures.push(format!("{key}: drag did not activate a divider"));
                }
                if expected.get(&key).map(|rows| rows.join("\n")).as_ref() != Some(&mask) {
                    failures.push(format!(
                        "{key}: border positions differ from the reviewed mask"
                    ));
                }
                checked.insert(key.clone());
                if let Some(record) = border_record {
                    println!("{record} {}", serde_json::json!({"key":key,"mask":mask}));
                }
                if capture {
                    let distinct_surface = !surface.ends_with("-diff")
                        && !surface.ends_with("-history")
                        && surface != "diff-active";
                    if (distinct_surface && (columns, rows) == (120, 36))
                        || (matches!(surface, "diff" | "diff-active") && columns == 200)
                        || (surface == "tree" && columns == 80)
                    {
                        crate::proof::capture(&key, &grid, &clusters);
                    }
                }
            }
        }
        assert!(
            expected.keys().all(|key| checked.contains(key)),
            "stale border mask"
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        for (name, source) in [
            ("tree", include_str!("tree_screen.rs")),
            ("diff", include_str!("diff.rs")),
            ("plan", include_str!("plan_dialog.rs")),
            ("overlays", include_str!("overlay.rs")),
            ("history", include_str!("history_screen.rs")),
            ("screen", include_str!("screen.rs")),
        ] {
            let production = source.split("#[cfg(test)]").next().unwrap();
            assert!(
                !production
                    .chars()
                    .any(|c| ('\u{2500}'..='\u{257f}').contains(&c)),
                "{name}: hardcoded line glyph bypasses the Lunatui symbol source"
            );
        }
    }

    #[test]
    fn snapshots_match_the_empty_screen() {
        for (columns, rows, label) in SIZES {
            let mut screen = Screen::with_initial_theme(Default::default());
            let (grid, clusters) = render_once(&mut screen, columns, rows);
            let snap = styled_snapshot(&grid, &clusters);
            let text = grid.display_text(&clusters);
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(lines.len(), usize::from(rows), "{label}");
            assert!(lines[0].contains("Trigmark"), "{label}");
            assert!(lines[1].trim().is_empty(), "{label}");
            assert!(lines[usize::from(rows) - 1].contains("[Q] Quit"), "{label}");
            assert!(
                lines[usize::from(rows) - 1].contains("[R] Rescan"),
                "{label}"
            );
            let expected = match label {
                "80x24" => include_str!("../snapshots/empty-80x24.txt"),
                "120x36" => include_str!("../snapshots/empty-120x36.txt"),
                "200x60" => include_str!("../snapshots/empty-200x60.txt"),
                _ => unreachable!(),
            };
            assert_eq!(snap, expected, "{label}");
        }
    }

    #[test]
    fn q_and_a_click_on_quit_both_leave() {
        let mut screen = Screen::new();
        let _ = render_once(&mut screen, 80, 24);
        let hit = quit_bounds(80, 24).unwrap();
        let quit_click = Event::Mouse(MouseEvent::new(
            MouseKind::Down(MouseButton::Left),
            hit.x + hit.width / 2,
            hit.y,
        ));
        assert_eq!(screen.update(&quit_click), ControlFlow::Break);

        let mut screen = Screen::new();
        let _ = render_once(&mut screen, 80, 24);
        let miss = Event::Mouse(MouseEvent::new(
            MouseKind::Down(MouseButton::Left),
            hit.x + hit.width,
            hit.y,
        ));
        assert_eq!(screen.update(&miss), ControlFlow::Continue);
        let key = Event::Key(KeyEvent::press(KeyCode::Char('q')));
        assert_eq!(screen.update(&key), ControlFlow::Break);
    }

    #[test]
    fn empty_frames_stay_under_the_budget() {
        for (columns, rows, _) in SIZES {
            if (columns, rows) == (120, 36) {
                continue;
            }
            let mut screen = Screen::new();
            let mut samples = Vec::new();
            for _ in 0..32 {
                samples.push(cpu_cost(|| {
                    let _ = render_once(&mut screen, columns, rows);
                }));
            }
            let worst = samples.iter().copied().max().unwrap();
            assert!(
                worst < Duration::from_millis(8),
                "{columns}x{rows} worst {worst:?} over {} samples",
                samples.len()
            );
        }
    }

    #[test]
    fn rescan_without_a_worker_leaves_the_empty_screen() {
        let mut screen = Screen::new();
        let key = Event::Key(KeyEvent::press(KeyCode::Char('r')));
        assert_eq!(screen.update(&key), ControlFlow::Continue);
        assert!(!screen.needs_animation_frames());
        let text = frame_text(80, 24);
        assert!(!text.contains("scanning"));
        assert!(!text.contains("scan failed"));
    }

    struct Unlock(Option<std::sync::mpsc::Sender<()>>);

    impl Drop for Unlock {
        fn drop(&mut self) {
            if let Some(sender) = self.0.take() {
                let _ = sender.send(());
            }
        }
    }

    #[test]
    fn a_delayed_scan_keeps_the_screen_responsive() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let unlock = Unlock(Some(release_tx));
        let worker = crate::worker::launch(
            Box::new(move || {
                let _ = entered_tx.send(Duration::from_secs(2));
                let _ = release_rx.recv();
                Ok(empty_report())
            }),
            Duration::ZERO,
        );
        let mut screen = Screen::with_worker(worker);
        let started = Instant::now();
        let (grid, clusters) = render_once(&mut screen, 80, 24);
        let text = grid.display_text(&clusters);
        assert!(text.contains("scanning"), "{text}");
        let key = Event::Key(KeyEvent::press(KeyCode::Char('q')));
        assert_eq!(screen.update(&key), ControlFlow::Break);
        assert!(screen.needs_animation_frames());
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(entered_rx.recv().unwrap(), Duration::from_secs(2));
        drop(unlock);
        drop(screen);
    }

    #[test]
    fn notes_clear_a_finished_scan_and_show_a_failure() {
        let worker = crate::worker::launch(Box::new(|| Ok(empty_report())), Duration::ZERO);
        let mut screen = Screen::with_worker(worker);
        screen.kick = false;
        screen.apply_note(Note::Ready(empty_report()));
        assert!(!screen.needs_animation_frames());
        let (grid, clusters) = render_once(&mut screen, 80, 24);
        let idle = grid.display_text(&clusters);
        assert!(!idle.contains("scanning"), "{idle}");
        screen.apply_note(Note::Failed("unavailable".to_string()));
        let (grid, clusters) = render_once(&mut screen, 80, 24);
        let failed = grid.display_text(&clusters);
        assert!(failed.contains("scan failed"), "{failed}");
        assert!(!screen.needs_animation_frames());
    }

    #[test]
    fn rescan_marks_scanning_without_waiting_for_the_worker() {
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let unlock = Unlock(Some(release_tx));
        let worker = crate::worker::launch(
            Box::new(move || {
                let _ = release_rx.recv();
                Ok(empty_report())
            }),
            Duration::from_millis(200),
        );
        let mut screen = Screen::with_worker(worker);
        screen.kick = false;
        screen.apply_note(Note::Ready(empty_report()));
        let started = Instant::now();
        let key = Event::Key(KeyEvent::press(KeyCode::Char('r')));
        assert_eq!(screen.update(&key), ControlFlow::Continue);
        assert!(screen.needs_animation_frames());
        let (grid, clusters) = render_once(&mut screen, 80, 24);
        let text = grid.display_text(&clusters);
        assert!(text.contains("scanning"), "{text}");
        assert!(started.elapsed() < Duration::from_millis(200));
        drop(unlock);
        drop(screen);
    }

    #[test]
    fn quitting_returns_while_the_scan_is_blocked() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let worker = crate::worker::launch(
            Box::new(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(empty_report())
            }),
            Duration::ZERO,
        );
        let mut screen = Screen::with_worker(worker);
        let _ = render_once(&mut screen, 80, 24);
        entered_rx.recv().unwrap();
        let started = Instant::now();
        drop(screen);
        let elapsed = started.elapsed();
        drop(release_tx);
        assert!(
            elapsed < Duration::from_millis(200),
            "quit waited {elapsed:?}"
        );
    }

    fn capture_refresh(screen: &mut Screen, name: &str) -> String {
        let (grid, clusters) = render_once(screen, 120, 36);
        let text = grid.display_text(&clusters);
        if std::env::var_os("TRIGMARK_CAPTURE").is_some() {
            let colors: Vec<Vec<String>> = (0..36)
                .map(|y| {
                    (0..120)
                        .map(|x| {
                            let style = grid.get(x, y).unwrap().style();
                            format!("{:?} {:?}", style.fg, style.bg)
                        })
                        .collect()
                })
                .collect();
            println!(
                "TRIGMARK_FRAME {}",
                serde_json::json!({"name":name,"text":text,"colors":colors})
            );
        }
        text
    }

    #[test]
    fn refresh_keeps_expansion_selection_and_marks_even_after_a_failed_scan() {
        for failed in [false, true] {
            let report = ScanReport {
                entries: vec![
                    entry(".config/aaa/a.conf", Status::Conflict),
                    entry(".config/zeta/a.conf", Status::LocalOverride),
                    entry(".config/zeta/b.conf", Status::LocalOverride),
                ],
                ..empty_report()
            };
            let mut screen = Screen::with_report(&report);
            press(&mut screen, "GlG ");
            assert_eq!(
                screen
                    .review()
                    .unwrap()
                    .view()
                    .selected_entry()
                    .unwrap()
                    .path,
                ".config/zeta/b.conf"
            );
            let before = if !failed {
                Some(capture_refresh(&mut screen, "01-before-refresh"))
            } else {
                None
            };
            screen.apply_note(Note::Scanning);
            if let Some(before) = before {
                let during = capture_refresh(&mut screen, "02-refresh-in-progress");
                assert_eq!(
                    before
                        .lines()
                        .zip(during.lines())
                        .filter(|(a, b)| a != b)
                        .count(),
                    1
                );
                assert!(during.contains("b.conf"));
                press(&mut screen, "k");
                assert_eq!(
                    screen
                        .review()
                        .unwrap()
                        .view()
                        .selected_entry()
                        .unwrap()
                        .path,
                    ".config/zeta/a.conf"
                );
                press(&mut screen, "j");
            }
            if failed {
                screen.apply_note(Note::Failed("temporary scan error".into()));
                let failed = capture_refresh(&mut screen, "04-failed-scan-retains-rows");
                assert!(failed.contains("b.conf"));
                assert!(failed.contains("temporary scan error"));
                press(&mut screen, "t");
                assert!(screen.take_action().is_none());
                assert!(notice(&screen).contains("rescan successfully"));
            }
            let mut updated = report.clone();
            updated
                .entries
                .insert(0, entry(".config/000/new.conf", Status::Conflict));
            screen.apply_note(Note::Ready(updated));
            if !failed {
                capture_refresh(&mut screen, "03-refreshed");
            }
            let view = screen.review().unwrap().view();
            assert_eq!(view.selected_entry().unwrap().path, ".config/zeta/b.conf");
            assert_eq!(view.marked_count(), 1);
            assert!(view
                .rows()
                .iter()
                .filter_map(|row| row.entry)
                .any(|id| view.entries()[id].path == ".config/zeta/a.conf"));
        }
    }

    #[test]
    fn finished_scans_keep_distinct_reports() {
        let step = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = std::sync::Arc::clone(&step);
        let worker = crate::worker::launch(
            Box::new(move || {
                let index = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(named_report(if index == 0 { "one" } else { "two" }))
            }),
            Duration::ZERO,
        );
        let mut screen = Screen::with_worker(worker);
        screen.kick = false;
        screen.request_rescan();
        wait_for_version(&mut screen, "one");
        screen.request_rescan();
        wait_for_version(&mut screen, "two");
    }

    fn wait_for_version(screen: &mut Screen, version: &str) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            screen.apply_notes();
            if screen
                .report
                .as_ref()
                .is_some_and(|report| report.package_version == version)
                && !matches!(screen.phase, Phase::Scanning)
            {
                return;
            }
            assert!(Instant::now() < deadline, "missing {version}");
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_file_change_wakes_the_idle_screen_without_a_key() {
        if std::env::var_os("TRIGMARK_HOST_CHILD").is_some() {
            host_child();
            return;
        }
        host_parent();
    }

    fn host_child() {
        use std::io::Read;
        use std::os::fd::FromRawFd;
        let mut trigger = unsafe { std::fs::File::from_raw_fd(3) };
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let step = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = std::sync::Arc::clone(&step);
        let worker = crate::worker::launch(
            Box::new(move || {
                let index = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if index == 0 {
                    let _ = release_rx.recv();
                    Ok(named_report("report-one"))
                } else {
                    Err("zzqq unreachable".to_string())
                }
            }),
            Duration::ZERO,
        );
        let changes = worker.changes();
        std::thread::spawn(move || {
            let mut byte = [0_u8; 1];
            loop {
                if trigger.read(&mut byte).ok() != Some(1) {
                    break;
                }
                if byte[0] == b'R' {
                    let _ = release_tx.send(());
                } else if byte[0] == b'C' {
                    changes.changed();
                }
            }
        });
        let _ = launch_worker(worker);
    }

    fn host_parent() {
        use std::io::{Read, Write};
        use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        use std::sync::mpsc;

        let (master, slave) = open_pty();
        let slave_fd = slave.as_raw_fd();
        let stdin_fd = unsafe { libc::dup(slave_fd) };
        let stdout_fd = unsafe { libc::dup(slave_fd) };
        assert!(stdin_fd >= 0 && stdout_fd >= 0);
        drop(slave);
        let mut master_write = master.try_clone().unwrap();
        let (mut parent_trigger, child_trigger) = std::os::unix::net::UnixStream::pair().unwrap();
        let trigger_fd = child_trigger.into_raw_fd();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .arg("screen::tests::a_file_change_wakes_the_idle_screen_without_a_key")
            .arg("--exact")
            .arg("--nocapture")
            .arg("--test-threads=1")
            .env("TRIGMARK_HOST_CHILD", "1")
            .stdin(unsafe { Stdio::from_raw_fd(stdin_fd) })
            .stdout(unsafe { Stdio::from_raw_fd(stdout_fd) })
            .stderr(Stdio::piped());
        unsafe {
            command.pre_exec(move || {
                if trigger_fd != 3 {
                    let copied = libc::dup2(trigger_fd, 3);
                    if copied < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    libc::close(trigger_fd);
                }
                Ok(())
            });
        }
        let mut child = command.spawn().unwrap();
        let pid = child.id() as i32;
        let captured = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let stored = std::sync::Arc::clone(&captured);
        let (text_tx, text_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut master = master;
            let mut buffer = [0_u8; 4096];
            loop {
                match master.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(size) => {
                        let mut text = stored.lock().unwrap_or_else(|err| err.into_inner());
                        text.push_str(&String::from_utf8_lossy(&buffer[..size]));
                        drop(text);
                        if text_tx.send(()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let started = wait_text(&captured, &text_rx, "scanning", Duration::from_secs(5));
        parent_trigger.write_all(b"R").unwrap();
        parent_trigger.flush().unwrap();
        let ready = wait_text(&captured, &text_rx, "report-one", Duration::from_secs(5));
        parent_trigger.write_all(b"C").unwrap();
        parent_trigger.flush().unwrap();
        let failed = wait_text(&captured, &text_rx, "zzqq", Duration::from_secs(5));
        let _ = master_write.write_all(b"q");
        let _ = master_write.flush();
        let (done_tx, done_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = child.wait();
            let _ = done_tx.send(());
        });
        if done_rx.recv_timeout(Duration::from_secs(2)).is_err() {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        assert!(
            started && ready && failed,
            "started {started} ready {ready} failed {failed}"
        );
    }

    fn wait_text(
        captured: &std::sync::Mutex<String>,
        rx: &std::sync::mpsc::Receiver<()>,
        needle: &str,
        timeout: Duration,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if captured
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .contains(needle)
            {
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            match rx.recv_timeout(remaining) {
                Ok(()) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return false,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return captured
                        .lock()
                        .unwrap_or_else(|err| err.into_inner())
                        .contains(needle);
                }
            }
        }
    }

    fn open_pty() -> (std::fs::File, std::fs::File) {
        use std::os::fd::FromRawFd;
        let mut master = -1;
        let mut slave = -1;
        let rc = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(rc, 0);
        let size = libc::winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(master, libc::TIOCSWINSZ, &size);
        }
        (unsafe { std::fs::File::from_raw_fd(master) }, unsafe {
            std::fs::File::from_raw_fd(slave)
        })
    }

    use std::cell::RefCell;
    use std::rc::Rc;

    use trigmark_core::{
        prepare, Action as ResolveAction, BaseProvenance, PlanView, RelPath, ResolveInput,
        ScanEntry, Status,
    };

    #[derive(Default)]
    struct Log {
        proposed: Vec<(ResolveAction, Vec<String>)>,
        applied: Vec<String>,
        ignored: Vec<Vec<String>>,
    }

    struct Fake {
        log: Rc<RefCell<Log>>,
        fail_propose: bool,
        fail_apply: bool,
    }

    fn input(path: &str, ours: &str, theirs: &str) -> ResolveInput {
        ResolveInput {
            path: path.to_string(),
            root: "config".to_string(),
            rel: RelPath::new(path.trim_start_matches(".config/")).unwrap(),
            volatile: false,
            link: false,
            unreadable: false,
            base: Some(b"old\n".to_vec()),
            ours: Some(ours.as_bytes().to_vec()),
            theirs: Some(theirs.as_bytes().to_vec()),
        }
    }

    impl Resolver for Fake {
        fn propose(&mut self, action: ResolveAction, paths: &[String]) -> Result<Proposal, String> {
            self.log
                .borrow_mut()
                .proposed
                .push((action, paths.to_vec()));
            if self.fail_propose {
                return Err("cannot load the files".to_string());
            }
            let inputs: Vec<ResolveInput> = paths
                .iter()
                .map(|path| {
                    if path.ends_with("same.conf") {
                        input(path, "same\n", "same\n")
                    } else {
                        input(path, "mine\n", "theirs\n")
                    }
                })
                .collect();
            let prepared = prepare(
                action,
                &inputs,
                "txn-1",
                "2026-06-01T00:00:00Z",
                "4.5.0-3",
                &[],
            )
            .map_err(|error| error.to_string())?;
            let skipped = prepared
                .skipped
                .iter()
                .map(|skip| format!("{} {}", skip.path, skip.reason.label()))
                .collect();
            let view = match prepared.plan.as_ref() {
                Some(plan) => PlanView::build(plan, "STATE", &prepared.contents),
                None => PlanView::build(
                    &trigmark_core::Plan::new("none", "t", "v", Vec::new(), &[]).unwrap(),
                    "STATE",
                    &[],
                ),
            };
            Ok(Proposal {
                prepared,
                view,
                skipped,
            })
        }

        fn propose_result(&mut self, file: &crate::EditedFile) -> Result<Proposal, String> {
            if self.fail_propose {
                return Err("cannot load the files".to_string());
            }
            self.log
                .borrow_mut()
                .proposed
                .push((ResolveAction::Merge, vec![file.path.clone()]));
            let input = ResolveInput {
                path: file.path.clone(),
                root: "config".into(),
                rel: RelPath::new(file.path.trim_start_matches(".config/")).unwrap(),
                volatile: false,
                link: false,
                unreadable: false,
                base: None,
                ours: file.before.clone(),
                theirs: file.template.clone(),
            };
            let prepared = trigmark_core::prepare_result(
                &input,
                &file.result,
                "txn-1",
                "2026-06-01T00:00:00Z",
                "4.5.0-3",
                &[],
            )
            .unwrap();
            let view =
                PlanView::build(prepared.plan.as_ref().unwrap(), "STATE", &prepared.contents);
            Ok(Proposal {
                prepared,
                view,
                skipped: vec![],
            })
        }

        fn ignore(&mut self, paths: &[String]) -> Result<String, String> {
            self.log.borrow_mut().ignored.push(paths.to_vec());
            if self.fail_propose {
                return Err("cannot load the files".to_string());
            }
            Ok(format!("Ignored {} file(s).", paths.len()))
        }

        fn apply(&mut self, proposal: &Proposal) -> Result<String, String> {
            let id = proposal.view.id.clone();
            self.log.borrow_mut().applied.push(id.clone());
            if self.fail_apply {
                return Err("NOT APPLIED: the files changed on disk".to_string());
            }
            Ok(format!(
                "Applied {} file(s) as {id}.",
                proposal.prepared.writes.len()
            ))
        }
    }

    fn entry(path: &str, status: Status) -> ScanEntry {
        ScanEntry {
            path: path.to_string(),
            template: Some(format!("config/{}", path.trim_start_matches(".config/"))),
            status,
            badge: None,
            base: BaseProvenance::None,
            volatile: false,
            note: String::new(),
        }
    }

    fn actionable(fail_propose: bool, fail_apply: bool) -> (Screen, Rc<RefCell<Log>>) {
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![
                entry(".config/a.conf", Status::Conflict),
                entry(".config/b.conf", Status::UpstreamChanged),
                entry(".config/same.conf", Status::Unchanged),
            ],
            backups: Vec::new(),
            ignored: 0,
        };
        let log = Rc::new(RefCell::new(Log::default()));
        let screen = Screen::with_report(&report).with_resolver(Box::new(Fake {
            log: Rc::clone(&log),
            fail_propose,
            fail_apply,
        }));
        (screen, log)
    }

    fn press(screen: &mut Screen, keys: &str) {
        for c in keys.chars() {
            let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Char(c))));
        }
    }

    fn shown(screen: &mut Screen) -> String {
        let (grid, clusters) = render_once(screen, 120, 36);
        grid.display_text(&clusters)
    }

    fn notice(screen: &Screen) -> String {
        screen
            .review()
            .and_then(|review| review.notice().map(str::to_string))
            .unwrap_or_default()
    }

    #[test]
    fn take_upstream_opens_the_plan_dialog_and_nothing_is_written_until_it_is_confirmed() {
        let (mut screen, log) = actionable(false, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jt");
        assert_eq!(
            log.borrow().proposed,
            [(
                ResolveAction::TakeUpstream,
                vec![".config/a.conf".to_string()]
            )]
        );
        assert!(log.borrow().applied.is_empty());
        let text = shown(&mut screen);
        assert!(text.contains("Apply plan txn-1"), "{text}");
        assert!(text.contains("take upstream .config/a.conf"), "{text}");
        assert!(text.contains("[>Cancel<]"), "{text}");
    }

    #[test]
    fn cancelling_the_dialog_writes_nothing_and_says_so() {
        for keys in ["n", "q", "\n"] {
            let (mut screen, log) = actionable(false, false);
            let _ = shown(&mut screen);
            press(&mut screen, "jjt");
            if keys == "\n" {
                let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
            } else {
                press(&mut screen, keys);
            }
            assert!(log.borrow().applied.is_empty(), "{keys:?}");
            assert!(
                notice(&screen).contains("Cancelled"),
                "{keys:?} {}",
                notice(&screen)
            );
            assert!(!shown(&mut screen).contains("Apply plan"), "{keys:?}");
        }
    }

    #[test]
    fn q_inside_the_dialog_cancels_it_and_does_not_leave_the_program() {
        let (mut screen, _) = actionable(false, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jjt");
        assert_eq!(
            screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
            ControlFlow::Continue
        );
        assert_eq!(
            screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
            ControlFlow::Break
        );
    }

    #[test]
    fn confirming_with_y_or_the_mouse_applies_once_and_reports_the_result() {
        for method in ["y", "tab-enter", "click"] {
            let (mut screen, log) = actionable(false, false);
            let _ = shown(&mut screen);
            press(&mut screen, "jjt");
            let _ = shown(&mut screen);
            match method {
                "y" => press(&mut screen, "y"),
                "tab-enter" => {
                    let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Tab)));
                    let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
                }
                _ => {
                    let text = shown(&mut screen);
                    let row = text
                        .lines()
                        .position(|line| line.contains("[ Confirm ]"))
                        .unwrap() as u16;
                    let column = text
                        .lines()
                        .nth(row as usize)
                        .unwrap()
                        .find("[ Confirm ]")
                        .unwrap() as u16
                        + 3;
                    let _ = screen.update(&Event::Mouse(MouseEvent::new(
                        MouseKind::Down(MouseButton::Left),
                        column,
                        row,
                    )));
                }
            }
            assert_eq!(log.borrow().applied, ["txn-1"], "{method}");
            assert_eq!(
                notice(&screen),
                "APPLIED: take upstream — .config/b.conf. Applied 1 file(s) as txn-1.",
                "{method}"
            );
            assert!(!shown(&mut screen).contains("Apply plan"), "{method}");
        }
    }

    #[test]
    fn i_ignores_the_selected_file_and_reports_it_without_a_plan() {
        let (mut screen, log) = actionable(false, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jji");
        assert_eq!(log.borrow().ignored.len(), 1);
        assert_eq!(log.borrow().ignored[0].len(), 1);
        assert!(log.borrow().proposed.is_empty());
        assert_eq!(notice(&screen), "Ignored 1 file(s).");
        assert!(!shown(&mut screen).contains("Apply plan"));
    }

    #[test]
    fn i_ignores_every_marked_file_in_one_call() {
        let (mut screen, log) = actionable(false, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jj ");
        press(&mut screen, "j ");
        press(&mut screen, "i");
        assert_eq!(log.borrow().ignored.len(), 1);
        assert_eq!(log.borrow().ignored[0].len(), 2);
        assert_eq!(notice(&screen), "Ignored 2 file(s).");
    }

    #[test]
    fn a_failed_ignore_is_reported_as_not_ignored() {
        let (mut screen, log) = actionable(true, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jji");
        assert_eq!(log.borrow().ignored.len(), 1);
        assert_eq!(notice(&screen), "Not ignored: cannot load the files");
    }

    #[test]
    fn marked_files_go_to_one_proposal_and_one_apply() {
        let (mut screen, log) = actionable(false, false);
        let _ = shown(&mut screen);
        press(&mut screen, "j ");
        press(&mut screen, "j ");
        press(&mut screen, "o");
        assert_eq!(log.borrow().proposed.len(), 1);
        assert_eq!(log.borrow().proposed[0].0, ResolveAction::KeepMine);
        assert_eq!(
            log.borrow().proposed[0].1,
            [".config/a.conf", ".config/b.conf"]
        );
        press(&mut screen, "y");
        assert_eq!(log.borrow().applied.len(), 1);
    }

    #[test]
    fn keep_and_merge_use_the_same_dialog_with_their_own_actions() {
        for (key, action) in [('o', ResolveAction::KeepMine), ('m', ResolveAction::Merge)] {
            let (mut screen, log) = actionable(false, false);
            let _ = shown(&mut screen);
            press(&mut screen, "jj");
            press(&mut screen, &key.to_string());
            assert_eq!(log.borrow().proposed[0].0, action);
        }
    }

    #[test]
    fn a_selection_with_nothing_to_do_shows_why_and_opens_no_dialog() {
        let (mut screen, log) = actionable(false, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jjjt");
        assert_eq!(log.borrow().proposed.len(), 1);
        assert!(
            notice(&screen).starts_with("NO CHANGES: .config/same.conf nothing to do"),
            "{}",
            notice(&screen)
        );
        assert!(!shown(&mut screen).contains("Apply plan"));
        assert!(log.borrow().applied.is_empty());
    }

    #[test]
    fn a_failing_proposal_or_apply_is_shown_not_hidden() {
        let (mut screen, log) = actionable(true, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jjt");
        assert_eq!(notice(&screen), "NOT APPLIED: cannot load the files");
        assert!(log.borrow().applied.is_empty());

        let (mut screen, log) = actionable(false, true);
        let _ = shown(&mut screen);
        press(&mut screen, "jjty");
        assert_eq!(log.borrow().applied.len(), 1);
        assert_eq!(notice(&screen), "NOT APPLIED: the files changed on disk");
    }

    #[test]
    fn without_a_resolver_the_keys_only_report_the_action() {
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            backups: Vec::new(),
            ignored: 0,
        };
        let mut screen = Screen::with_report(&report);
        let _ = shown(&mut screen);
        press(&mut screen, "jt");
        assert_eq!(
            screen.take_action(),
            Some(Action::Take(vec![".config/a.conf".to_string()]))
        );
        assert!(!shown(&mut screen).contains("Apply plan"));
    }

    #[test]
    fn a_confirmed_action_rescans_and_the_result_survives_the_new_report() {
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let unlock = Unlock(Some(release_tx));
        let worker = crate::worker::launch(
            Box::new(move || {
                let _ = release_rx.recv();
                Ok(empty_report())
            }),
            Duration::from_millis(200),
        );
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            backups: Vec::new(),
            ignored: 0,
        };
        let log = Rc::new(RefCell::new(Log::default()));
        let mut screen = Screen::with_worker(worker).with_resolver(Box::new(Fake {
            log: Rc::clone(&log),
            fail_propose: false,
            fail_apply: false,
        }));
        screen.kick = false;
        screen.apply_note(Note::Ready(report.clone()));
        let _ = shown(&mut screen);
        press(&mut screen, "jty");
        assert_eq!(log.borrow().applied, ["txn-1"]);
        assert!(screen.needs_animation_frames());
        screen.apply_note(Note::Ready(report));
        assert!(!screen.needs_animation_frames());
        assert_eq!(
            notice(&screen),
            "APPLIED: take upstream — .config/a.conf. Applied 1 file(s) as txn-1."
        );
        drop(unlock);
        drop(screen);
    }

    #[test]
    fn a_scan_that_starts_while_the_dialog_is_open_cancels_it_so_a_hidden_plan_cannot_be_confirmed()
    {
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let unlock = Unlock(Some(release_tx));
        let worker = crate::worker::launch(
            Box::new(move || {
                let _ = release_rx.recv();
                Ok(empty_report())
            }),
            Duration::from_millis(200),
        );
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            backups: Vec::new(),
            ignored: 0,
        };
        let log = Rc::new(RefCell::new(Log::default()));
        let mut screen = Screen::with_worker(worker).with_resolver(Box::new(Fake {
            log: Rc::clone(&log),
            fail_propose: false,
            fail_apply: false,
        }));
        screen.kick = false;
        screen.apply_note(Note::Ready(report.clone()));
        let _ = shown(&mut screen);
        press(&mut screen, "jt");
        assert!(shown(&mut screen).contains("Apply plan"));
        screen.apply_note(Note::Scanning);
        assert!(!shown(&mut screen).contains("Apply plan"));
        press(&mut screen, "y");
        press(&mut screen, "\n");
        assert!(log.borrow().applied.is_empty());
        screen.apply_note(Note::Ready(report));
        assert!(
            notice(&screen).contains("plan was cancelled"),
            "{}",
            notice(&screen)
        );
        press(&mut screen, "y");
        assert!(log.borrow().applied.is_empty());
        drop(unlock);
        drop(screen);
    }

    #[test]
    fn a_failed_scan_also_cancels_an_open_dialog() {
        let (mut screen, log) = actionable(false, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jt");
        screen.apply_note(Note::Failed("boom".to_string()));
        press(&mut screen, "y");
        assert!(log.borrow().applied.is_empty());
        assert!(!shown(&mut screen).contains("Apply plan"));
    }

    use trigmark_core::{HistoryRow, HistoryView, UndoKind, UndoLine, UndoPreview};

    #[derive(Default)]
    struct HistoryLog {
        listed: usize,
        proposed: Vec<(String, bool)>,
        applied: Vec<(String, Vec<String>)>,
    }

    struct FakeHistory {
        log: Rc<RefCell<HistoryLog>>,
        fail_rows: bool,
        fail_apply: bool,
        diverged: bool,
        empty_undo: bool,
    }

    fn history_row(id: &str) -> HistoryRow {
        HistoryRow {
            id: id.to_string(),
            time: "2026-11-12T10:30:00Z".to_string(),
            package_version: "4.5.0-3".to_string(),
            files: 1,
            actions: "1 take upstream".to_string(),
        }
    }

    impl Historian for FakeHistory {
        fn rows(&mut self) -> Result<HistoryView, String> {
            self.log.borrow_mut().listed += 1;
            if self.fail_rows {
                return Err("the state directory is unreadable".to_string());
            }
            Ok(HistoryView {
                rows: vec![history_row("resolve-2"), history_row("resolve-1")],
                unreadable: Vec::new(),
            })
        }

        fn propose(&mut self, target: &str, force: bool) -> Result<UndoProposal, String> {
            self.log
                .borrow_mut()
                .proposed
                .push((target.to_string(), force));
            let line = |path: &str, kind| UndoLine {
                path: path.to_string(),
                kind,
            };
            let mut lines = Vec::new();
            if !self.empty_undo {
                lines.push(line(".config/a.conf", UndoKind::Restore));
            }
            if self.diverged {
                lines.push(line(
                    ".config/b.conf",
                    UndoKind::Diverged {
                        expected: Some("aa".repeat(32)),
                        found: None,
                    },
                ));
            }
            let preview = UndoPreview {
                target: target.to_string(),
                id: "undo-9".to_string(),
                time: "2026-11-12T11:00:00Z".to_string(),
                package_version: "4.5.0-3".to_string(),
                lines,
                bases: Vec::new(),
                prune: Vec::new(),
            };
            let forced: Vec<String> = if force {
                preview.diverged().into_iter().map(str::to_string).collect()
            } else {
                Vec::new()
            };
            let view = preview.plan_view("STATE", &forced);
            Ok(UndoProposal {
                preview,
                view,
                forced,
            })
        }

        fn apply(&mut self, proposal: &UndoProposal) -> Result<String, String> {
            self.log
                .borrow_mut()
                .applied
                .push((proposal.preview.target.clone(), proposal.forced.clone()));
            if self.fail_apply {
                return Err("changed since; nothing was written".to_string());
            }
            Ok(format!("Undid {}.", proposal.preview.target))
        }
    }

    fn historian(
        fail_rows: bool,
        fail_apply: bool,
        diverged: bool,
        empty_undo: bool,
    ) -> (FakeHistory, Rc<RefCell<HistoryLog>>) {
        let log = Rc::new(RefCell::new(HistoryLog::default()));
        (
            FakeHistory {
                log: Rc::clone(&log),
                fail_rows,
                fail_apply,
                diverged,
                empty_undo,
            },
            log,
        )
    }

    fn with_history(fake: FakeHistory) -> Screen {
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            backups: Vec::new(),
            ignored: 0,
        };
        Screen::with_report(&report).with_historian(Box::new(fake))
    }

    fn history_notice(screen: &Screen) -> String {
        screen
            .history()
            .and_then(|history| history.notice().map(str::to_string))
            .unwrap_or_default()
    }

    #[test]
    fn capital_h_opens_the_history_and_q_goes_back_to_the_tree_not_out_of_the_program() {
        let (fake, log) = historian(false, false, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        assert_eq!(log.borrow().listed, 1);
        let text = shown(&mut screen);
        assert!(text.contains("History  2 transactions"), "{text}");
        assert!(text.contains("resolve-2"), "{text}");
        assert_eq!(
            screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
            ControlFlow::Continue
        );
        assert!(screen.history().is_none());
        assert!(shown(&mut screen).contains("a.conf"));
        assert_eq!(
            screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
            ControlFlow::Break
        );
    }

    #[test]
    fn without_a_historian_the_key_only_reports_the_action() {
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            backups: Vec::new(),
            ignored: 0,
        };
        let mut screen = Screen::with_report(&report);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        assert_eq!(screen.take_action(), Some(Action::History));
        assert!(screen.history().is_none());
    }

    #[test]
    fn a_history_that_cannot_be_read_is_reported_on_the_tree() {
        let (fake, _) = historian(true, false, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        assert!(screen.history().is_none());
        assert_eq!(notice(&screen), "the state directory is unreadable");
    }

    #[test]
    fn enter_opens_the_undo_dialog_and_nothing_is_written_until_it_is_confirmed() {
        let (fake, log) = historian(false, false, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
        assert_eq!(log.borrow().proposed, [("resolve-2".to_string(), false)]);
        assert!(log.borrow().applied.is_empty());
        let text = shown(&mut screen);
        assert!(text.contains("Apply plan undo-9"), "{text}");
        assert!(text.contains("[+] undo          .config/a.conf"), "{text}");
        assert!(text.contains("restore the saved original"), "{text}");
        assert!(text.contains("[>Cancel<]"), "{text}");
    }

    #[test]
    fn u_on_the_tree_proposes_undoing_the_newest_transaction_and_writes_nothing() {
        let (fake, log) = historian(false, false, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "u");
        assert_eq!(log.borrow().proposed, [("resolve-2".to_string(), false)]);
        assert!(log.borrow().applied.is_empty());
        assert!(screen.history().is_none());
        let text = shown(&mut screen);
        assert!(text.contains("Apply plan undo-9"), "{text}");
        press(&mut screen, "y");
        assert_eq!(log.borrow().applied.len(), 1);
    }

    fn watched(context: Context) -> (Screen, Rc<RefCell<HistoryLog>>) {
        let (screen, _) = differing(false, false);
        let (fake, log) = historian(false, false, false, false);
        let mut screen = screen
            .with_historian(Box::new(fake))
            .with_resolver(Box::new(Fake {
                log: Rc::new(RefCell::new(Log::default())),
                fail_propose: false,
                fail_apply: false,
            }));
        let _ = shown(&mut screen);
        match context {
            Context::Tree => {}
            Context::History => press(&mut screen, "H"),
            Context::Diff => {
                press(&mut screen, "j");
                enter(&mut screen);
            }
        }
        let _ = shown(&mut screen);
        (screen, log)
    }

    fn assert_outcome_color(screen: &mut Screen, label: &str, token: Token) {
        let (grid, clusters) = render_once(screen, 120, 36);
        let text = grid.display_text(&clusters);
        let (y, line) = text
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(label))
            .unwrap();
        let at = line.find(label).unwrap();
        let x = line[..at].chars().count();
        assert_eq!(
            grid.get(x as u16, y as u16).unwrap().style().fg,
            screen.initial_theme.chrome.resolve(token)
        );
    }

    #[test]
    fn a_refused_action_stays_error_colored_when_the_file_is_opened_in_the_diff() {
        let (reader, _) = differing(false, false);
        let mut screen = reader.with_resolver(Box::new(Fake {
            log: Rc::new(RefCell::new(Log::default())),
            fail_propose: false,
            fail_apply: true,
        }));
        let _ = shown(&mut screen);
        press(&mut screen, "jty");
        assert!(notice(&screen).starts_with("NOT APPLIED:"));
        assert_outcome_color(&mut screen, "NOT APPLIED:", Token::Fail);
        enter(&mut screen);
        assert!(screen.diff().is_some());
        let text = shown(&mut screen);
        assert!(
            text.contains("NOT APPLIED:") && text.contains("[preview]"),
            "{text}"
        );
        assert_outcome_color(&mut screen, "NOT APPLIED:", Token::Fail);
        escape(&mut screen);
        assert!(notice(&screen).starts_with("NOT APPLIED:"));
    }

    #[test]
    fn a_new_error_remains_visible_after_a_persistent_action_outcome() {
        let (reader, _) = differing(true, false);
        let mut screen = reader.with_resolver(Box::new(Fake {
            log: Rc::new(RefCell::new(Log::default())),
            fail_propose: false,
            fail_apply: true,
        }));
        let _ = shown(&mut screen);
        press(&mut screen, "jty");
        assert!(notice(&screen).starts_with("NOT APPLIED:"));
        enter(&mut screen);
        assert!(screen.diff().is_none());
        assert_eq!(notice(&screen), "the package database is unreadable");
        assert!(shown(&mut screen).contains("the package database is unreadable"));
    }

    #[test]
    fn undo_success_failure_and_cancellation_stay_colored_in_history() {
        for (fail, cancel, label, token) in [
            (false, false, "UNDONE:", Token::Ok),
            (true, false, "UNDO FAILED:", Token::Fail),
            (false, true, "NOT APPLIED: Cancelled", Token::Warn),
        ] {
            let (fake, log) = historian(false, fail, false, false);
            let mut screen = with_history(fake);
            press(&mut screen, "H");
            enter(&mut screen);
            if cancel {
                escape(&mut screen);
            } else {
                press(&mut screen, "y");
            }
            assert!(history_notice(&screen).contains(label));
            assert_outcome_color(&mut screen, label, token);
            press(&mut screen, "j");
            assert!(history_notice(&screen).contains(label));
            assert_outcome_color(&mut screen, label, token);
            if cancel {
                assert!(log.borrow().applied.is_empty());
            }
        }
    }

    #[test]
    fn a_partial_write_error_requests_a_fresh_scan_and_keeps_its_red_outcome() {
        struct Partial(Fake);
        impl Resolver for Partial {
            fn propose(
                &mut self,
                action: ResolveAction,
                paths: &[String],
            ) -> Result<Proposal, String> {
                self.0.propose(action, paths)
            }
            fn propose_result(&mut self, file: &crate::EditedFile) -> Result<Proposal, String> {
                self.0.propose_result(file)
            }
            fn ignore(&mut self, paths: &[String]) -> Result<String, String> {
                self.0.ignore(paths)
            }
            fn apply(&mut self, _: &Proposal) -> Result<String, String> {
                Err("PARTLY APPLIED: one file changed before the second write failed".into())
            }
        }
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let scans = std::sync::Arc::clone(&count);
        let worker = crate::spawn_scan(move || {
            let n = scans.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(ScanReport {
                package_version: n.to_string(),
                entries: vec![entry(".config/a.conf", Status::Conflict)],
                ..empty_report()
            })
        });
        let mut screen = Screen::with_worker(worker).with_resolver(Box::new(Partial(Fake {
            log: Rc::new(RefCell::new(Log::default())),
            fail_propose: false,
            fail_apply: false,
        })));
        let _ = shown(&mut screen);
        wait_for_version(&mut screen, "0");
        press(&mut screen, "jty");
        assert!(matches!(screen.phase, Phase::Scanning));
        assert!(notice(&screen).contains("PARTLY APPLIED:"));
        wait_for_version(&mut screen, "1");
        assert!(count.load(std::sync::atomic::Ordering::SeqCst) >= 2);
        assert!(notice(&screen).contains("PARTLY APPLIED:"));
        assert_outcome_color(&mut screen, "PARTLY APPLIED:", Token::Fail);
    }

    #[test]
    fn a_successful_action_survives_the_refreshed_row_and_uses_the_success_color() {
        let (mut screen, _) = actionable(false, false);
        let _ = shown(&mut screen);
        press(&mut screen, "jty");
        assert!(notice(&screen).starts_with("APPLIED:"));
        let updated = ScanReport {
            entries: vec![
                entry(".config/a.conf", Status::Unchanged),
                entry(".config/b.conf", Status::Conflict),
            ],
            ..empty_report()
        };
        screen.apply_note(Note::Ready(updated));
        assert!(notice(&screen).contains("APPLIED: take upstream"));
        assert_eq!(
            screen.review().unwrap().view().entries()[0].status,
            Status::Unchanged
        );
        assert_outcome_color(&mut screen, "APPLIED:", Token::Ok);
    }

    #[test]
    fn scan_errors_keep_their_failure_color_beside_each_outcome() {
        for (tone, token) in [
            (Tone::Applied, Token::Ok),
            (Tone::Error, Token::Fail),
            (Tone::Cancelled, Token::Warn),
        ] {
            let (mut screen, _) = actionable(false, false);
            let _ = shown(&mut screen);
            screen.show_outcome("OUTCOME: retained".into(), tone);
            screen.apply_note(Note::Failed("scan failed".into()));
            assert!(shown(&mut screen).contains("scan failed"));
            assert_outcome_color(&mut screen, "OUTCOME:", token);
            assert_outcome_color(&mut screen, "Scan failed:", Token::Fail);
            let (grid, clusters) = render_once(&mut screen, 120, 36);
            crate::proof::capture(&format!("mixed-status-{tone:?}"), &grid, &clusters);
        }
    }

    #[test]
    fn every_global_key_acts_on_every_screen() {
        for context in [Context::Tree, Context::History, Context::Diff] {
            for command in crate::commands::GLOBAL_COMMANDS {
                let (mut screen, log) = watched(context);
                let chord = command.chords()[0];
                let _ = screen.update(&Event::Key(
                    KeyEvent::press(chord.code()).modifiers(chord.modifiers()),
                ));
                let acted = match command {
                    GlobalCommand::Help => screen.help().is_some(),
                    GlobalCommand::Palette => screen.palette().is_some(),
                    GlobalCommand::UndoLast => {
                        log.borrow().proposed == [("resolve-2".to_string(), false)]
                    }
                };
                assert!(acted, "{context:?} {}", command.id());
            }
        }
    }

    #[test]
    fn u_in_the_diff_opens_the_undo_dialog_and_is_ignored_while_a_plan_is_open() {
        let (mut screen, log) = watched(Context::Diff);
        press(&mut screen, "u");
        assert_eq!(log.borrow().proposed.len(), 1);
        assert!(shown(&mut screen).contains("Apply plan undo-9"));
        press(&mut screen, "n");
        assert!(screen.diff().is_some());
        press(&mut screen, "o");
        press(&mut screen, "w");
        assert!(screen.modal.is_some());
        let before = log.borrow().proposed.len();
        press(&mut screen, "u");
        assert_eq!(log.borrow().proposed.len(), before);
    }

    #[test]
    fn the_diff_palette_lists_undo_and_running_it_proposes_the_undo() {
        let (mut screen, log) = watched(Context::Diff);
        let _ = through_palette(&mut screen, "Undo the last transaction");
        assert_eq!(log.borrow().proposed, [("resolve-2".to_string(), false)]);
    }

    #[test]
    fn u_without_a_historian_or_with_a_failing_one_says_so() {
        let (fake, _) = historian(true, false, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "u");
        assert_eq!(notice(&screen), "the state directory is unreadable");
        assert!(!shown(&mut screen).contains("Apply plan"));
    }

    #[test]
    fn a_rescan_cancelled_tree_undo_replaces_the_previous_outcome() {
        let (fake, log) = historian(false, false, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        screen.show_outcome("APPLIED: previous write".into(), Tone::Applied);
        press(&mut screen, "u");
        assert!(screen.modal.is_some());
        let cleared_for_dialog = screen.outcome.is_none();
        screen.apply_note(Note::Scanning);
        assert!(screen.modal.is_none());
        screen.apply_note(Note::Ready(ScanReport {
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            ..empty_report()
        }));
        let text = shown(&mut screen);
        assert!(
            text.contains("the plan was cancelled. Nothing was written."),
            "{text}"
        );
        assert!(!text.contains("APPLIED: previous write"));
        assert!(cleared_for_dialog);
        assert!(log.borrow().applied.is_empty());
        let (grid, clusters) = render_once(&mut screen, 120, 36);
        crate::proof::capture("tree-undo-cancelled-by-rescan", &grid, &clusters);
    }

    #[test]
    fn cancelling_the_undo_dialog_writes_nothing_and_keeps_the_history_open() {
        for keys in ["n", "q"] {
            let (fake, log) = historian(false, false, false, false);
            let mut screen = with_history(fake);
            let _ = shown(&mut screen);
            press(&mut screen, "H");
            let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
            press(&mut screen, keys);
            assert!(log.borrow().applied.is_empty(), "{keys}");
            assert!(screen.history().is_some(), "{keys}");
            assert_eq!(
                history_notice(&screen),
                "NOT APPLIED: Cancelled. Nothing was written."
            );
            assert!(!shown(&mut screen).contains("Apply plan"));
        }
    }

    #[test]
    fn confirming_undoes_once_refreshes_the_table_and_rescans_the_tree() {
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let unlock = Unlock(Some(release_tx));
        let worker = crate::worker::launch(
            Box::new(move || {
                let _ = release_rx.recv();
                Ok(empty_report())
            }),
            Duration::from_millis(200),
        );
        let (fake, log) = historian(false, false, false, false);
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            backups: Vec::new(),
            ignored: 0,
        };
        let mut screen = Screen::with_worker(worker).with_historian(Box::new(fake));
        screen.kick = false;
        screen.apply_note(Note::Ready(report));
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
        press(&mut screen, "y");
        assert_eq!(
            log.borrow().applied,
            [("resolve-2".to_string(), Vec::new())]
        );
        assert_eq!(log.borrow().listed, 2);
        assert_eq!(history_notice(&screen), "UNDONE: Undid resolve-2.");
        assert!(screen.needs_animation_frames());
        assert!(screen.history().is_some());
        drop(unlock);
        drop(screen);
    }

    #[test]
    fn a_failed_undo_is_shown_on_the_history_and_the_table_is_reloaded() {
        let (fake, log) = historian(false, true, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
        press(&mut screen, "y");
        assert_eq!(log.borrow().applied.len(), 1);
        assert_eq!(log.borrow().listed, 2);
        assert_eq!(
            history_notice(&screen),
            "UNDO FAILED: changed since; nothing was written"
        );
        assert!(screen.history().is_some());
    }

    #[test]
    fn a_file_changed_since_stays_out_of_the_plan_until_u_forces_it() {
        let (fake, log) = historian(false, false, true, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
        let text = shown(&mut screen);
        assert!(text.contains("1 of 1 files will be written"), "{text}");
        assert!(!text.contains("b.conf"), "{text}");
        assert_eq!(
            history_notice(&screen),
            "1 file(s) changed since and stay as they are; U restores them too"
        );
        press(&mut screen, "n");

        press(&mut screen, "U");
        assert_eq!(
            log.borrow().proposed,
            [
                ("resolve-2".to_string(), false),
                ("resolve-2".to_string(), true)
            ]
        );
        let text = shown(&mut screen);
        assert!(text.contains("2 of 2 files will be written"), "{text}");
        assert!(text.contains("b.conf"), "{text}");
        press(&mut screen, "y");
        assert_eq!(
            log.borrow().applied,
            [("resolve-2".to_string(), vec![".config/b.conf".to_string()])]
        );
    }

    #[test]
    fn an_undo_with_nothing_to_restore_says_why_and_opens_no_dialog() {
        let (fake, log) = historian(false, false, false, true);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
        assert_eq!(
            history_notice(&screen),
            "Nothing to undo in that transaction."
        );
        assert!(!shown(&mut screen).contains("Apply plan"));
        assert!(log.borrow().applied.is_empty());

        let (fake, _) = historian(false, false, true, true);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
        assert_eq!(
            history_notice(&screen),
            "1 file(s) changed since; U restores them anyway"
        );
    }

    #[test]
    fn undo_last_while_a_scan_runs_is_refused_with_a_message() {
        let (fake, log) = historian(false, false, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        screen.apply_note(Note::Scanning);
        press(&mut screen, "u");
        let text = shown(&mut screen);
        assert!(text.contains("NOT APPLIED: Scan in progress"), "{text}");
        assert!(screen.modal.is_none());
        assert!(log.borrow().proposed.is_empty());
        screen.apply_note(Note::Ready(empty_report()));
        press(&mut screen, "u");
        assert_eq!(log.borrow().proposed.len(), 1);
    }

    #[test]
    fn a_scan_that_starts_under_the_history_does_not_cancel_the_undo_dialog() {
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let unlock = Unlock(Some(release_tx));
        let worker = crate::worker::launch(
            Box::new(move || {
                let _ = release_rx.recv();
                Ok(empty_report())
            }),
            Duration::from_millis(200),
        );
        let (fake, log) = historian(false, false, false, false);
        let mut screen = Screen::with_worker(worker).with_historian(Box::new(fake));
        screen.kick = false;
        screen.apply_note(Note::Ready(empty_report()));
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
        screen.apply_note(Note::Scanning);
        assert!(shown(&mut screen).contains("Apply plan undo-9"));
        press(&mut screen, "y");
        assert_eq!(log.borrow().applied.len(), 1);
        drop(unlock);
        drop(screen);
    }

    #[test]
    fn r_reloads_the_history() {
        let (fake, log) = historian(false, false, false, false);
        let mut screen = with_history(fake);
        let _ = shown(&mut screen);
        press(&mut screen, "H");
        press(&mut screen, "r");
        assert_eq!(log.borrow().listed, 2);
    }

    use trigmark_core::{DiffContent, FileDiff};

    struct FakeDiffer {
        asked: Rc<RefCell<Vec<String>>>,
        fail: bool,
        binary: bool,
    }

    impl Differ for FakeDiffer {
        fn diff(&mut self, path: &str) -> Result<FileDiff, String> {
            self.asked.borrow_mut().push(path.to_string());
            if self.fail {
                return Err("the package database is unreadable".to_string());
            }
            let text = |text: &str| DiffContent::Text {
                sha256: "ab".repeat(32),
                text: text.to_string(),
            };
            Ok(FileDiff {
                path: path.to_string(),
                status: Status::Conflict,
                badge: None,
                provenance: BaseProvenance::Reviewed,
                note: String::new(),
                base: text("alpha\nhello\n"),
                ours: if self.binary {
                    DiffContent::Unreadable
                } else {
                    text("alpha\nHELLO\n")
                },
                theirs: text("alpha\nhola\n"),
            })
        }
    }

    fn differing(fail: bool, binary: bool) -> (Screen, Rc<RefCell<Vec<String>>>) {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            backups: Vec::new(),
            ignored: 0,
        };
        let screen = Screen::with_report(&report).with_differ(Box::new(FakeDiffer {
            asked: Rc::clone(&asked),
            fail,
            binary,
        }));
        (screen, asked)
    }

    fn enter(screen: &mut Screen) {
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)));
    }

    fn escape(screen: &mut Screen) {
        let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Esc)));
    }

    fn wide(screen: &mut Screen) -> String {
        let (grid, clusters) = render_once(screen, 200, 40);
        grid.display_text(&clusters)
    }

    #[test]
    fn enter_on_a_file_of_the_live_screen_opens_its_diff() {
        let (mut screen, asked) = differing(false, false);
        let _ = wide(&mut screen);
        press(&mut screen, "j");
        enter(&mut screen);
        assert_eq!(asked.borrow().as_slice(), [".config/a.conf"]);
        assert!(screen.diff().is_some());
        let text = wide(&mut screen);
        assert!(
            text.lines()
                .next()
                .unwrap()
                .contains("Diff  .config/a.conf"),
            "{text}"
        );
        for needle in ["hello", "HELLO", "hola"] {
            assert!(text.contains(needle), "{needle}\n{text}");
        }
        assert!(!text.contains("Trigmark"), "{text}");
    }

    #[test]
    fn v_cycles_the_layouts_of_the_opened_diff() {
        let (mut screen, _) = differing(false, false);
        let _ = wide(&mut screen);
        press(&mut screen, "j");
        enter(&mut screen);
        let four = wide(&mut screen);
        assert!(four.contains("hunks"), "{four}");
        press(&mut screen, "v");
        let two = wide(&mut screen);
        assert!(
            two.contains("result") && !two.lines().nth(1).unwrap_or("").contains("hunks"),
            "{two}"
        );
        press(&mut screen, "v");
        assert!(wide(&mut screen).contains("stacked"));
        assert!(screen.diff().is_some());
    }

    #[test]
    fn escape_returns_to_the_tree_with_its_selection_and_q_does_too() {
        for leave in ["escape", "q"] {
            let (mut screen, _) = differing(false, false);
            let _ = wide(&mut screen);
            press(&mut screen, "j");
            enter(&mut screen);
            assert!(screen.diff().is_some());
            if leave == "escape" {
                escape(&mut screen);
            } else {
                assert_eq!(
                    screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
                    ControlFlow::Continue
                );
            }
            assert!(screen.diff().is_none(), "{leave}");
            let text = wide(&mut screen);
            assert!(
                text.contains("Trigmark") && text.contains("a.conf"),
                "{leave}\n{text}"
            );
            assert!(!text.contains("hunks"), "{leave}\n{text}");
            assert_eq!(
                screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
                ControlFlow::Break,
                "{leave}"
            );
        }
    }

    #[test]
    fn the_diff_can_be_opened_again_after_leaving_it() {
        let (mut screen, asked) = differing(false, false);
        let _ = wide(&mut screen);
        press(&mut screen, "j");
        enter(&mut screen);
        escape(&mut screen);
        enter(&mut screen);
        assert!(screen.diff().is_some());
        assert_eq!(asked.borrow().len(), 2);
    }

    #[test]
    fn a_diff_that_cannot_be_shown_says_why_on_the_tree() {
        for (fail, binary, expected) in [
            (true, false, "the package database is unreadable"),
            (false, true, ".config/a.conf: the live side is unreadable"),
        ] {
            let (mut screen, _) = differing(fail, binary);
            let _ = wide(&mut screen);
            press(&mut screen, "j");
            enter(&mut screen);
            assert!(screen.diff().is_none());
            assert_eq!(notice(&screen), expected);
        }
    }

    #[test]
    fn enter_on_a_directory_opens_no_diff() {
        let (mut screen, asked) = differing(false, false);
        let _ = wide(&mut screen);
        enter(&mut screen);
        assert!(screen.diff().is_none());
        assert!(asked.borrow().is_empty());
    }

    #[test]
    fn without_a_differ_the_open_action_is_only_reported() {
        let report = ScanReport {
            package_version: "4.5.0-3".to_string(),
            reviewed_version: None,
            entries: vec![entry(".config/a.conf", Status::Conflict)],
            backups: Vec::new(),
            ignored: 0,
        };
        let mut screen = Screen::with_report(&report);
        let _ = wide(&mut screen);
        press(&mut screen, "j");
        enter(&mut screen);
        assert_eq!(
            screen.take_action(),
            Some(Action::Open(".config/a.conf".to_string()))
        );
        assert!(screen.diff().is_none());
    }

    #[test]
    fn a_rescan_finishing_under_the_diff_leaves_it_open() {
        let (mut screen, _) = differing(false, false);
        let _ = wide(&mut screen);
        press(&mut screen, "j");
        enter(&mut screen);
        screen.apply_note(Note::Scanning);
        screen.apply_note(Note::Ready(empty_report()));
        assert!(screen.diff().is_some());
        assert!(wide(&mut screen).contains("hunks"));
    }

    #[test]
    fn the_diff_and_the_history_open_from_the_same_tree_one_after_the_other() {
        let (differ, _) = differing(false, false);
        let (fake, _) = historian(false, false, false, false);
        let mut screen = differ.with_historian(Box::new(fake));
        let _ = wide(&mut screen);
        press(&mut screen, "j");
        enter(&mut screen);
        assert!(screen.diff().is_some());
        press(&mut screen, "H");
        assert!(screen.history().is_none());
        escape(&mut screen);
        press(&mut screen, "H");
        assert!(screen.history().is_some() && screen.diff().is_none());
        press(&mut screen, "q");
        press(&mut screen, "j");
        enter(&mut screen);
        assert!(screen.diff().is_some() && screen.history().is_none());
    }

    use crate::commands::{
        keymap_of, Context, GlobalCommand, HistoryCommand, TreeCommand, HISTORY_COMMANDS,
        TREE_COMMANDS,
    };

    fn everything() -> Screen {
        let (screen, _) = differing(false, false);
        let (fake, _) = historian(false, false, false, false);
        let log = Rc::new(RefCell::new(Log::default()));
        screen
            .with_historian(Box::new(fake))
            .with_resolver(Box::new(Fake {
                log,
                fail_propose: false,
                fail_apply: false,
            }))
    }

    fn chord_event(command: &lunatui_runtime::keymap::Command) -> Event {
        let chord = command.chords()[0];
        Event::Key(KeyEvent::press(chord.code()).modifiers(chord.modifiers()))
    }

    fn through_palette(screen: &mut Screen, title: &str) -> ControlFlow {
        press(screen, ":");
        assert!(screen.palette().is_some(), "{title}");
        press(screen, title);
        for _ in 0..80 {
            if screen
                .palette()
                .and_then(|palette| palette.selected_title())
                == Some(title)
            {
                break;
            }
            let _ = screen.update(&Event::Key(KeyEvent::press(KeyCode::Down)));
        }
        assert_eq!(
            screen
                .palette()
                .and_then(|palette| palette.selected_title()),
            Some(title)
        );
        screen.update(&Event::Key(KeyEvent::press(KeyCode::Enter)))
    }

    fn observed(screen: &mut Screen, flow: ControlFlow) -> (ControlFlow, String, Option<Action>) {
        let (grid, clusters) =
            crate::plan_dialog::with_test_zone("UTC0", || render_once(screen, 120, 36));
        (flow, grid.display_text(&clusters), screen.take_action())
    }

    fn at(context: Context) -> Screen {
        let mut screen = everything();
        let _ = shown(&mut screen);
        match context {
            Context::Tree => {}
            Context::History => press(&mut screen, "H"),
            Context::Diff => {
                press(&mut screen, "j");
                enter(&mut screen);
            }
        }
        let _ = shown(&mut screen);
        screen
    }

    #[test]
    fn the_palette_runs_every_tree_action_exactly_like_its_key() {
        for command in TREE_COMMANDS {
            let found = keymap_of(Context::Tree);
            let registered = found
                .commands()
                .iter()
                .find(|candidate| candidate.id() == command.id())
                .unwrap();
            let mut keyed = at(Context::Tree);
            let flow = keyed.update(&chord_event(registered));
            let by_key = observed(&mut keyed, flow);
            let mut palette = at(Context::Tree);
            let flow = through_palette(&mut palette, command.title());
            let by_palette = observed(&mut palette, flow);
            assert!(palette.palette().is_none(), "{}", command.id());
            assert_eq!(by_key, by_palette, "{}", command.id());
        }
    }

    #[test]
    fn the_palette_runs_every_history_action_exactly_like_its_key() {
        for command in HISTORY_COMMANDS {
            let found = keymap_of(Context::History);
            let registered = found
                .commands()
                .iter()
                .find(|candidate| candidate.id() == command.id())
                .unwrap();
            let mut keyed = at(Context::History);
            let flow = keyed.update(&chord_event(registered));
            let by_key = observed(&mut keyed, flow);
            let mut palette = at(Context::History);
            let flow = through_palette(&mut palette, command.title());
            let by_palette = observed(&mut palette, flow);
            assert_eq!(by_key, by_palette, "{}", command.id());
        }
    }

    #[test]
    fn the_palette_runs_every_diff_action_exactly_like_its_key() {
        for command in keymap_of(Context::Diff).commands() {
            if command.id() == "diff.edit" {
                continue;
            }
            let mut keyed = at(Context::Diff);
            let flow = keyed.update(&chord_event(command));
            let by_key = observed(&mut keyed, flow);
            let mut palette = at(Context::Diff);
            let flow = through_palette(&mut palette, command.title());
            let by_palette = observed(&mut palette, flow);
            assert_eq!(by_key, by_palette, "{}", command.id());
        }
    }

    #[test]
    fn the_palette_and_the_keys_both_change_something_for_the_actions_that_show_a_change() {
        let mut screen = at(Context::Tree);
        let before = shown(&mut screen);
        let _ = through_palette(&mut screen, "Filter: conflict");
        let after = shown(&mut screen);
        assert_ne!(before, after);
        assert!(after.contains("filter: conflict"), "{after}");

        let mut screen = at(Context::Tree);
        let flow = through_palette(&mut screen, "Quit");
        assert_eq!(flow, ControlFlow::Break);

        let mut screen = at(Context::Tree);
        let _ = through_palette(&mut screen, "Keep mine");
        assert!(shown(&mut screen).contains("Apply plan"));

        let mut screen = at(Context::Tree);
        let _ = through_palette(&mut screen, "Open the history");
        assert!(screen.history().is_some());
    }

    #[test]
    fn question_mark_opens_the_help_of_the_current_screen_generated_from_its_keymaps() {
        for (context, section) in [
            (Context::Tree, "Tree"),
            (Context::History, "History"),
            (Context::Diff, "Diff"),
        ] {
            let mut screen = at(context);
            press(&mut screen, "?");
            let help = screen.help().expect("help");
            assert_eq!(
                help.lines(),
                crate::commands::help_lines(context).as_slice()
            );
            let (grid, clusters) = render_once(&mut screen, 100, 60);
            let text = grid.display_text(&clusters);
            assert!(text.contains("Trigmark  Help"), "{text}");
            let first_section = text
                .lines()
                .skip(1)
                .filter(|line| !line.starts_with("  ") && !line.trim().is_empty())
                .nth(1)
                .unwrap_or("");
            assert_eq!(first_section.trim(), section, "{text}");
            for command in keymap_of(context).commands() {
                assert!(
                    text.contains(command.title()),
                    "{context:?} {}",
                    command.id()
                );
            }
            press(&mut screen, "j");
            assert!(screen.help().is_some());
            escape(&mut screen);
            assert!(screen.help().is_none());
        }
    }

    #[test]
    fn q_in_the_help_closes_it_and_does_not_leave_the_program() {
        let mut screen = at(Context::Tree);
        press(&mut screen, "?");
        assert_eq!(
            screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
            ControlFlow::Continue
        );
        assert!(screen.help().is_none());
        assert_eq!(
            screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
            ControlFlow::Break
        );
    }

    #[test]
    fn keys_typed_into_the_palette_do_not_reach_the_screen_underneath() {
        let mut screen = at(Context::Tree);
        press(&mut screen, ":");
        assert_eq!(
            screen.update(&Event::Key(KeyEvent::press(KeyCode::Char('q')))),
            ControlFlow::Continue
        );
        assert_eq!(screen.palette().map(|palette| palette.query()), Some("q"));
        escape(&mut screen);
        assert!(screen.palette().is_none());
        assert!(screen.diff().is_none() && screen.history().is_none());
    }

    #[test]
    fn question_mark_and_colon_are_text_while_searching() {
        let mut screen = at(Context::Tree);
        press(&mut screen, "/?:");
        assert!(screen.help().is_none() && screen.palette().is_none());
        assert!(shown(&mut screen).contains("search: ?:"));
    }

    #[test]
    fn neither_opens_while_the_first_scan_is_running() {
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let unlock = Unlock(Some(release_tx));
        let worker = crate::worker::launch(
            Box::new(move || {
                let _ = release_rx.recv();
                Ok(empty_report())
            }),
            Duration::from_millis(200),
        );
        let mut screen = Screen::with_worker(worker);
        let _ = shown(&mut screen);
        press(&mut screen, "?:");
        assert!(screen.help().is_none() && screen.palette().is_none());
        drop(unlock);
        drop(screen);
    }

    #[test]
    fn the_hint_bar_offers_help_and_the_palette_and_a_click_opens_them() {
        let mut screen = at(Context::Tree);
        let text = wide(&mut screen);
        let row = text
            .lines()
            .position(|line| line.contains("[?] Help"))
            .unwrap() as u16;
        let line = text.lines().nth(row as usize).unwrap();
        let column = |needle: &str| line[..line.find(needle).unwrap()].chars().count() as u16 + 1;
        let click = |column, row| {
            Event::Mouse(MouseEvent::new(
                MouseKind::Down(MouseButton::Left),
                column,
                row,
            ))
        };
        let _ = screen.update(&click(column("[?] Help"), row));
        assert!(screen.help().is_some());
        escape(&mut screen);
        let _ = screen.update(&click(column("[:] Palette"), row));
        assert!(screen.palette().is_some());
    }

    #[test]
    fn the_diff_hint_bar_opens_help_and_the_palette_and_quits() {
        let mut screen = at(Context::Diff);
        let text = wide(&mut screen);
        let row = text.lines().count() as u16 - 1;
        let line = text.lines().last().unwrap();
        let column = |needle: &str| line[..line.find(needle).unwrap()].chars().count() as u16 + 1;
        let click = |column, row| {
            Event::Mouse(MouseEvent::new(
                MouseKind::Down(MouseButton::Left),
                column,
                row,
            ))
        };
        let _ = screen.update(&click(column("[?] Help"), row));
        assert!(screen.help().is_some());
        escape(&mut screen);
        assert!(screen.help().is_none() && screen.diff().is_some());
        let _ = screen.update(&click(column("[:] Palette"), row));
        assert!(screen.palette().is_some());
        escape(&mut screen);
        let _ = screen.update(&click(column("[Q] Quit"), row));
        assert!(screen.diff().is_none());
    }

    type Builder = Box<dyn Fn() -> Screen>;

    fn resized_frame(build: &dyn Fn() -> Screen, first: (u16, u16), then: (u16, u16)) -> String {
        let mut screen = build();
        let _ = render_once(&mut screen, first.0, first.1);
        let _ = screen.update(&Event::Resize(then.0, then.1));
        let (grid, clusters) = render_once(&mut screen, then.0, then.1);
        styled_snapshot(&grid, &clusters)
    }

    fn fresh_frame(build: &dyn Fn() -> Screen, size: (u16, u16)) -> String {
        let mut screen = build();
        let (grid, clusters) = render_once(&mut screen, size.0, size.1);
        styled_snapshot(&grid, &clusters)
    }

    #[test]
    fn every_screen_and_overlay_repaints_for_the_new_size_after_a_resize() {
        let scenarios: Vec<(&str, Builder)> = vec![
            ("tree", Box::new(|| at(Context::Tree))),
            ("history", Box::new(|| at(Context::History))),
            ("diff", Box::new(|| at(Context::Diff))),
            (
                "plan dialog",
                Box::new(|| {
                    let mut screen = at(Context::Tree);
                    press(&mut screen, "o");
                    screen
                }),
            ),
            (
                "undo dialog",
                Box::new(|| {
                    let mut screen = at(Context::History);
                    enter(&mut screen);
                    screen
                }),
            ),
            (
                "help",
                Box::new(|| {
                    let mut screen = at(Context::Diff);
                    press(&mut screen, "?");
                    screen
                }),
            ),
            (
                "palette",
                Box::new(|| {
                    let mut screen = at(Context::Tree);
                    press(&mut screen, ":");
                    screen
                }),
            ),
        ];
        for (name, build) in &scenarios {
            for (first, then) in [
                ((120_u16, 36_u16), (80_u16, 24_u16)),
                ((80, 24), (200, 50)),
                ((200, 50), (100, 30)),
            ] {
                crate::plan_dialog::with_test_zone("UTC0", || {
                    assert_eq!(
                        resized_frame(build.as_ref(), first, then),
                        fresh_frame(build.as_ref(), then),
                        "{name} {first:?} -> {then:?}"
                    );
                });
            }
        }
    }

    #[test]
    fn the_palette_works_in_the_diff_and_the_history_and_leaves_with_escape() {
        let mut screen = at(Context::Diff);
        press(&mut screen, ":");
        assert!(screen.palette().is_some());
        let titles: Vec<String> = screen
            .palette()
            .unwrap()
            .titles()
            .iter()
            .map(|title| title.to_string())
            .collect();
        assert!(titles.iter().any(|title| title == "Layout"));
        escape(&mut screen);
        assert!(screen.palette().is_none() && screen.diff().is_some());
        let _ = through_palette(&mut screen, "Quit");
        assert!(screen.diff().is_none());
    }

    #[test]
    fn history_help_lists_the_history_actions() {
        let mut screen = at(Context::History);
        press(&mut screen, "?");
        let lines = screen.help().unwrap().lines().to_vec();
        for command in HISTORY_COMMANDS {
            assert!(
                lines.iter().any(|line| line.contains(command.title())),
                "{}",
                command.id()
            );
        }
        assert!(HistoryCommand::from_id("history.undo").is_some());
        assert!(TreeCommand::from_id("tree.quit").is_some());
    }

    #[test]
    fn the_screen_paints_the_active_lunatui_surface() {
        let mut screen = Screen::new();
        let (grid, _) = render_once(&mut screen, 80, 24);
        let painted = grid.get(0, 0).expect("cell").style().bg;
        let theme = crate::theme::ThemeColors::load().chrome;
        assert_eq!(painted, theme.resolve(lunatui_theme::Token::Surface0));
    }
}
