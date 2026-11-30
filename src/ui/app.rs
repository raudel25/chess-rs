//! Main application: control panel, board and background engines.

mod analysis;
mod puzzles;
mod review;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chess_rs::alphabeta::MiniMaxEngine;
use chess_rs::engine::{DEFAULT_MAX_MOVE_TIME, allocate_time};
use chess_rs::game::{Game, GameStatus};
use chess_rs::pgn::{self, PgnHeaders};
use chess_rs::{Engine, MAX_LEVEL, PlayerKind, Score, SearchInfo};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, RichText, Stroke, StrokeKind, Ui,
    Vec2, vec2,
};
use serde::{Deserialize, Serialize};
use shakmaty::{Color, Move, Piece, Position, Role};

use super::board::{self, BoardOptions, BoardState, BoardTheme};
use super::i18n::{Language, Tr};
use super::review_view::judgement_color;
use super::sound::{Sound, Sounds};
use analysis::{ANALYSIS_ARROW, LiveAnalysis};
use puzzles::PuzzleState;
use review::{ReviewJob, ReviewState};
#[cfg(target_os = "macos")]
use super::native_menu::{MenuAction, MenuState, NativeMenu};

/// Minimum pause before an engine moves when playing against a human.
const MIN_ENGINE_DELAY: Duration = Duration::from_millis(350);
/// Thinking time of the hint engine.
const HINT_TIME: Duration = Duration::from_millis(1500);
/// Common time controls: (minutes, increment in seconds).
const CLOCK_PRESETS: [(f32, f32); 6] = [(1.0, 0.0), (3.0, 2.0), (5.0, 0.0), (5.0, 3.0), (10.0, 5.0), (15.0, 10.0)];

const ACCENT: Color32 = Color32::from_rgb(255, 196, 64);
const PANEL_BG: Color32 = Color32::from_rgb(30, 31, 36);
const CARD_BG: Color32 = Color32::from_rgb(40, 42, 48);
const APP_BG: Color32 = Color32::from_rgb(22, 23, 27);
const MUTED: Color32 = Color32::from_rgb(150, 154, 165);
const HINT_ARROW: Color32 = Color32::from_rgba_premultiplied(40, 150, 70, 200);
const ENGINE_ARROW: Color32 = Color32::from_rgba_premultiplied(40, 100, 170, 170);
/// Storage key of the game in progress, restored when the app opens again.
const SAVED_GAME_KEY: &str = "saved_game";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum TimeMode {
    /// Each engine thinks a fixed time per move; the human has no limit.
    PerMove,
    /// Game clock with increment for both players.
    Clock,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    white: PlayerKind,
    black: PlayerKind,
    white_level: u8,
    black_level: u8,
    time_mode: TimeMode,
    time_per_move: f32,
    clock_minutes: f32,
    clock_increment: f32,
    /// Maximum an engine thinks per move when playing with a clock (seconds).
    clock_max_move: f32,
    /// Pause between moves when only engines play, so the game can be followed (seconds).
    engine_delay: f32,
    flipped: bool,
    theme: BoardTheme,
    show_coordinates: bool,
    show_legal_moves: bool,
    show_eval_bar: bool,
    show_engine_arrow: bool,
    /// Interface language (`None` until detected from the system).
    language: Option<Language>,
    sound: bool,
    show_analysis: bool,
    /// Puzzle to show when entering puzzle mode.
    puzzle_index: usize,
    puzzles_solved: u32,
    puzzles_failed: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            white: PlayerKind::Human,
            black: PlayerKind::MiniMax,
            white_level: 5,
            black_level: 5,
            time_mode: TimeMode::PerMove,
            time_per_move: 1.0,
            clock_minutes: 5.0,
            clock_increment: 3.0,
            clock_max_move: DEFAULT_MAX_MOVE_TIME.as_secs_f32(),
            engine_delay: 1.0,
            flipped: false,
            theme: BoardTheme::Wood,
            show_coordinates: true,
            show_legal_moves: true,
            show_eval_bar: true,
            show_engine_arrow: false,
            language: None,
            sound: true,
            show_analysis: false,
            puzzle_index: 0,
            puzzles_solved: 0,
            puzzles_failed: 0,
        }
    }
}

/// Game in progress saved between sessions.
#[derive(Serialize, Deserialize)]
struct SavedGame {
    pgn: String,
    clock_ms: [u64; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Play,
    Puzzles,
}

impl Settings {
    fn player(&self, color: Color) -> PlayerKind {
        color.fold_wb(self.white, self.black)
    }

    fn player_mut(&mut self, color: Color) -> &mut PlayerKind {
        match color {
            Color::White => &mut self.white,
            Color::Black => &mut self.black,
        }
    }

    fn level(&self, color: Color) -> u8 {
        color.fold_wb(self.white_level, self.black_level).clamp(1, MAX_LEVEL)
    }

    fn level_mut(&mut self, color: Color) -> &mut u8 {
        match color {
            Color::White => &mut self.white_level,
            Color::Black => &mut self.black_level,
        }
    }

    fn tr(&self) -> Tr {
        Tr(self.language.unwrap_or(Language::English))
    }

    /// Player name for display and for the PGN.
    fn player_name(&self, color: Color) -> String {
        let (kind, tr) = (self.player(color), self.tr());
        if kind.has_levels() { tr.player_with_level(kind, self.level(color)) } else { tr.player_kind(kind).to_string() }
    }

    fn clock_base(&self) -> Duration {
        Duration::from_secs_f32(self.clock_minutes * 60.0)
    }

    fn clock_increment(&self) -> Duration {
        Duration::from_secs_f32(self.clock_increment)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// New or loaded game: everything can be configured and nobody moves until Start is pressed.
    Setup,
    Playing,
}

/// End of the game, by the rules or on time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ending {
    Rules(GameStatus),
    /// `draw` if the opponent lacks the material to mate.
    Time { loser: Color, draw: bool },
}

impl Ending {
    fn winner(self) -> Option<Color> {
        match self {
            Ending::Rules(status) => status.winner(),
            Ending::Time { loser, draw: false } => Some(!loser),
            Ending::Time { .. } => None,
        }
    }

    fn description(self, tr: Tr) -> String {
        match self {
            Ending::Rules(status) => tr.status(status),
            Ending::Time { loser, draw: false } => tr.out_of_time(loser),
            Ending::Time { .. } => tr.time_draw().to_string(),
        }
    }

    fn result_token(self) -> &'static str {
        match self {
            Ending::Rules(status) => pgn::result_token(status),
            Ending::Time { draw: true, .. } => "1/2-1/2",
            Ending::Time { loser, .. } => loser.fold_wb("0-1", "1-0"),
        }
    }
}

struct Clock {
    remaining: [Duration; 2],
    /// Each player's time at the start of every half-move, restored on undo.
    history: Vec<[Duration; 2]>,
    last_tick: Option<Instant>,
}

impl Clock {
    fn new(base: Duration, plies: usize) -> Clock {
        Clock { remaining: [base; 2], history: vec![[base; 2]; plies + 1], last_tick: None }
    }
}

enum EngineMsg {
    Info(SearchInfo),
    Done(Option<Move>),
}

struct EngineJob {
    rx: Receiver<EngineMsg>,
    stop: Arc<AtomicBool>,
    ply: usize,
    color: Color,
    started: Instant,
}

struct Hint {
    ply: usize,
    mv: Move,
}

#[derive(Default)]
struct IoDialog {
    open: bool,
    text: String,
    error: Option<String>,
}

type SharedEngine = Arc<Mutex<Box<dyn Engine>>>;

pub struct ChessApp {
    settings: Settings,
    game: Game,
    phase: Phase,
    engines: [Option<SharedEngine>; 2],
    /// Level each engine is configured with (synced before every move).
    engine_levels: [u8; 2],
    job: Option<EngineJob>,
    /// Latest information from each engine (white, black).
    info: [Option<SearchInfo>; 2],
    /// Most recent evaluation from White's point of view.
    eval: Option<Score>,
    board: BoardState,
    /// `Some(ply)` while reviewing an earlier position.
    view_ply: Option<usize>,
    paused: bool,
    last_move_at: Instant,
    clock: Clock,
    /// Player who lost on time.
    flag: Option<Color>,
    hint: Option<Hint>,
    hint_job: Option<EngineJob>,
    /// Full-strength engine for hints, independent of the players.
    hint_engine: SharedEngine,
    io: IoDialog,
    /// Window title currently shown (it follows the language).
    title: String,
    mode: Mode,
    sounds: Sounds,
    review: Option<ReviewState>,
    review_job: Option<ReviewJob>,
    analysis: LiveAnalysis,
    puzzles: PuzzleState,
    /// The clock was restored from a saved game: starting must not reset it.
    clock_restored: bool,
    /// Native menu bar (macOS); elsewhere the menus are drawn inside the window.
    #[cfg(target_os = "macos")]
    native_menu: Option<NativeMenu>,
    error: Option<String>,
    notice: Option<String>,
    scroll_moves: bool,
}

fn index(color: Color) -> usize {
    color.fold_wb(0, 1)
}

fn format_score(score: Score) -> String {
    match score {
        Score::Cp(cp) => format!("{:+.2}", cp as f32 / 100.0),
        Score::Mate(n) if n > 0 => format!("M{n}"),
        Score::Mate(n) => format!("-M{}", -n),
    }
}

fn format_count(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.2}M", n as f64 / 1e6),
    }
}

fn format_clock(d: Duration) -> String {
    let secs = d.as_secs_f32();
    if secs < 10.0 {
        format!("{secs:.1}")
    } else {
        let total = d.as_secs();
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}

fn format_preset((minutes, increment): (f32, f32)) -> String {
    format!("{minutes}+{increment}")
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(CARD_BG)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(11.5).color(MUTED).strong());
}

/// Runs an engine on another thread and returns the channel it reports through.
fn spawn_engine(engine: SharedEngine, game: Game, limit: Duration, ctx: &egui::Context) -> (Receiver<EngineMsg>, Arc<AtomicBool>) {
    let (tx, rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let (thread_stop, thread_ctx) = (stop.clone(), ctx.clone());
    std::thread::spawn(move || {
        let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
        let info_tx = tx.clone();
        let info_ctx = thread_ctx.clone();
        let m = engine.choose(&game.context(), limit, &thread_stop, &mut |info| {
            let _ = info_tx.send(EngineMsg::Info(info));
            info_ctx.request_repaint();
        });
        let _ = tx.send(EngineMsg::Done(m));
        thread_ctx.request_repaint();
    });
    (rx, stop)
}

/// Reads an engine's pending messages: the latest information and, if it finished, its move.
fn drain(job: &EngineJob) -> (Option<SearchInfo>, Option<Option<Move>>) {
    let mut info = None;
    loop {
        match job.rx.try_recv() {
            Ok(EngineMsg::Info(i)) => info = Some(i),
            Ok(EngineMsg::Done(m)) => return (info, Some(m)),
            Err(TryRecvError::Empty) => return (info, None),
            Err(TryRecvError::Disconnected) => return (info, Some(None)),
        }
    }
}

/// Folder where games are saved.
fn games_dir() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from).unwrap_or_default();
    let documents = home.join("Documents");
    if documents.is_dir() { documents.join("chess-rs") } else { home.join("chess-rs") }
}

impl ChessApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> ChessApp {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        let saved: Option<Settings> = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY));
        // configuration saved before there were languages: the interface was in Spanish, keep it
        let previous_default = if saved.is_some() { Language::Spanish } else { Language::detect() };
        let mut settings = saved.unwrap_or_default();
        settings.language.get_or_insert(previous_default);
        let clock = Clock::new(settings.clock_base(), 0);
        let mut app = ChessApp {
            settings,
            game: Game::default(),
            phase: Phase::Setup,
            engines: [None, None],
            engine_levels: [MAX_LEVEL; 2],
            job: None,
            info: [None, None],
            eval: None,
            board: BoardState::default(),
            view_ply: None,
            paused: false,
            last_move_at: Instant::now(),
            clock,
            flag: None,
            hint: None,
            hint_job: None,
            hint_engine: Arc::new(Mutex::new(Box::new(MiniMaxEngine::new()))),
            io: IoDialog::default(),
            title: String::new(),
            mode: Mode::Play,
            sounds: Sounds::new(),
            review: None,
            review_job: None,
            analysis: LiveAnalysis::default(),
            puzzles: PuzzleState::default(),
            clock_restored: false,
            #[cfg(target_os = "macos")]
            native_menu: None,
            error: None,
            notice: None,
            scroll_moves: false,
        };
        app.new_game();
        if let Some(saved) = cc.storage.and_then(|s| eframe::get_value::<SavedGame>(s, SAVED_GAME_KEY)) {
            app.restore_game(saved);
        }
        #[cfg(target_os = "macos")]
        {
            app.native_menu = Some(NativeMenu::install(&cc.egui_ctx, app.menu_state()));
        }
        app
    }

    fn cancel_job(&mut self) {
        if let Some(job) = self.job.take() {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    fn cancel_hint(&mut self) {
        if let Some(job) = self.hint_job.take() {
            job.stop.store(true, Ordering::Relaxed);
        }
        self.hint = None;
    }

    /// Restores the game saved by the previous session, if it was not over.
    fn restore_game(&mut self, saved: SavedGame) {
        let Ok(game) = pgn::read_game(&saved.pgn) else { return };
        if game.ply() == 0 || game.status().is_over() {
            return;
        }
        let plies = game.ply();
        self.load_game(game);
        let remaining = saved.clock_ms.map(Duration::from_millis);
        self.clock = Clock { remaining, history: vec![remaining; plies + 1], last_tick: None };
        self.clock_restored = !remaining.iter().any(Duration::is_zero);
        self.notice = Some(self.settings.tr().game_restored().into());
    }

    fn sounds_play(&self, sound: Sound) {
        if self.settings.sound {
            self.sounds.play(sound);
        }
    }

    fn create_engine(&mut self, color: Color) {
        let kind = self.settings.player(color);
        let level = self.settings.level(color);
        self.engines[index(color)] = match kind.create_engine(level) {
            Ok(engine) => engine.map(|e| Arc::new(Mutex::new(e))),
            Err(e) => {
                self.error = Some(self.settings.tr().engine_error(&e));
                *self.settings.player_mut(color) = PlayerKind::Human;
                None
            }
        };
        self.engine_levels[index(color)] = level;
        self.info[index(color)] = None;
    }

    fn new_game(&mut self) {
        self.load_game(Game::default());
    }

    /// Sets up a game (new or loaded) in the setup phase.
    fn load_game(&mut self, game: Game) {
        self.cancel_job();
        self.cancel_hint();
        self.cancel_review();
        self.clock_restored = false;
        self.clock = Clock::new(self.settings.clock_base(), game.ply());
        self.game = game;
        self.phase = Phase::Setup;
        self.flag = None;
        self.error = None;
        self.eval = None;
        self.view_ply = None;
        self.paused = false;
        self.board.clear_selection();
        for color in Color::ALL {
            self.create_engine(color);
        }
        self.scroll_moves = true;
    }

    fn start_game(&mut self) {
        // the clock is configured during setup: the game starts from the chosen time
        if self.game.ply() == 0 || (self.settings.time_mode == TimeMode::Clock && !self.clock_restored) {
            self.clock = Clock::new(self.settings.clock_base(), self.game.ply());
        }
        self.phase = Phase::Playing;
        self.paused = false;
        self.notice = None;
        self.last_move_at = Instant::now();
    }

    fn ending(&self) -> Option<Ending> {
        if let Some(loser) = self.flag {
            return Some(Ending::Time { loser, draw: self.game.current().has_insufficient_material(!loser) });
        }
        let status = self.game.status();
        status.is_over().then_some(Ending::Rules(status))
    }

    fn human_count(&self) -> usize {
        Color::ALL.iter().filter(|&&c| self.settings.player(c) == PlayerKind::Human).count()
    }

    fn human_to_move(&self) -> bool {
        self.settings.player(self.game.current().turn()) == PlayerKind::Human
    }

    /// Pause before an engine moves: short against a human, configurable when only engines play.
    fn engine_delay(&self) -> Duration {
        if self.human_count() == 0 { Duration::from_secs_f32(self.settings.engine_delay) } else { MIN_ENGINE_DELAY }
    }

    /// It is an engine's turn but it has not started thinking because of the pause between moves.
    fn waiting_engine_delay(&self) -> bool {
        self.job.is_none() && !self.human_to_move() && self.last_move_at.elapsed() < self.engine_delay()
    }

    fn clock_running(&self) -> bool {
        // the pause between moves is for watching the board: it does not count on the engine's clock
        self.mode == Mode::Play
            && self.phase == Phase::Playing
            && self.settings.time_mode == TimeMode::Clock
            && !self.paused
            && self.ending().is_none()
            && !self.waiting_engine_delay()
    }

    /// Charges the elapsed time to the side to move.
    fn tick_clock(&mut self) {
        if !self.clock_running() {
            self.clock.last_tick = None;
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.clock.last_tick {
            let side = index(self.game.current().turn());
            self.clock.remaining[side] = self.clock.remaining[side].saturating_sub(now - last);
            if self.clock.remaining[side].is_zero() {
                self.flag = Some(self.game.current().turn());
                self.cancel_job();
                self.cancel_hint();
            }
        }
        self.clock.last_tick = Some(now);
    }

    fn undo(&mut self) {
        self.cancel_job();
        self.cancel_hint();
        self.view_ply = None;
        self.board.clear_selection();
        // against an engine, its reply is taken back too so it is the human's turn again
        let plies = if self.human_count() == 1 { 2 } else { 1 };
        for _ in 0..plies {
            self.game.undo();
        }
        if self.human_count() == 1 && !self.human_to_move() {
            self.game.undo();
        }
        let ply = self.game.ply();
        self.clock.history.truncate(ply + 1);
        if let Some(&times) = self.clock.history.get(ply) {
            self.clock.remaining = times;
        }
        self.clock.last_tick = None;
        self.flag = None;
        if self.human_count() == 0 {
            self.paused = true;
        }
        self.eval = None;
        self.last_move_at = Instant::now();
    }

    fn play_move(&mut self, m: Move, animate: bool) {
        self.tick_clock();
        if self.flag.is_some() {
            return;
        }
        let mover = index(self.game.current().turn());
        if self.game.play(m) {
            if self.settings.time_mode == TimeMode::Clock {
                self.clock.remaining[mover] += self.settings.clock_increment();
            }
            self.clock.history.push(self.clock.remaining);
            if animate {
                self.board.animate(m);
            }
            let sound = if self.mode == Mode::Play && self.ending().is_some() {
                Sound::GameEnd
            } else if self.game.current().is_check() {
                Sound::Check
            } else if m.is_capture() {
                Sound::Capture
            } else {
                Sound::Move
            };
            self.sounds_play(sound);
            self.cancel_hint();
            self.last_move_at = Instant::now();
            self.scroll_moves = true;
        }
    }

    /// Starts the engine whose turn it is on another thread, if appropriate.
    fn maybe_start_engine(&mut self, ctx: &egui::Context) {
        if self.mode != Mode::Play || self.phase != Phase::Playing || self.job.is_some() || self.paused || self.ending().is_some() {
            return;
        }
        let color = self.game.current().turn();
        let Some(engine) = self.engines[index(color)].clone() else { return };
        let delay = self.engine_delay().saturating_sub(self.last_move_at.elapsed());
        if !delay.is_zero() {
            ctx.request_repaint_after(delay);
            return;
        }

        // the level may have changed since the last move
        let level = self.settings.level(color);
        if self.engine_levels[index(color)] != level {
            engine.lock().unwrap_or_else(|e| e.into_inner()).set_level(level);
            self.engine_levels[index(color)] = level;
        }
        let limit = match self.settings.time_mode {
            TimeMode::PerMove => Duration::from_secs_f32(self.settings.time_per_move),
            TimeMode::Clock => allocate_time(
                self.clock.remaining[index(color)],
                self.settings.clock_increment(),
                Duration::from_secs_f32(self.settings.clock_max_move),
            ),
        };
        let (rx, stop) = spawn_engine(engine, self.game.clone(), limit, ctx);
        self.job = Some(EngineJob { rx, stop, ply: self.game.ply(), color, started: Instant::now() });
    }

    fn poll_engine(&mut self) {
        let Some(job) = &self.job else { return };
        let (color, ply) = (job.color, job.ply);
        let (info, done) = drain(job);
        if let Some(info) = info {
            if let Some(score) = info.score {
                self.eval = Some(color.fold_wb(score, score.negate()));
            }
            self.info[index(color)] = Some(info);
        }
        if let Some(m) = done {
            self.job = None;
            match m {
                Some(m) if ply == self.game.ply() => self.play_move(m, true),
                Some(_) => {}
                None => {
                    self.error = Some(self.settings.tr().engine_no_move(&self.settings.player_name(color)));
                    self.paused = true;
                }
            }
        }
    }

    fn request_hint(&mut self, ctx: &egui::Context) {
        if self.hint_job.is_some() || self.ending().is_some() || self.phase != Phase::Playing {
            return;
        }
        let (rx, stop) = spawn_engine(self.hint_engine.clone(), self.game.clone(), HINT_TIME, ctx);
        self.hint_job = Some(EngineJob { rx, stop, ply: self.game.ply(), color: self.game.current().turn(), started: Instant::now() });
    }

    fn poll_hint(&mut self) {
        let Some(job) = &self.hint_job else { return };
        let (color, ply) = (job.color, job.ply);
        let (info, done) = drain(job);
        if let Some(score) = info.and_then(|i| i.score) {
            self.eval = Some(color.fold_wb(score, score.negate()));
        }
        if let Some(m) = done {
            self.hint_job = None;
            if let Some(mv) = m.filter(|_| ply == self.game.ply()) {
                self.hint = Some(Hint { ply, mv });
            }
        }
    }

    fn pgn_text(&self) -> String {
        let result = self.ending().map_or("*", Ending::result_token);
        let date = pgn::today();
        let (white, black) = (self.settings.player_name(Color::White), self.settings.player_name(Color::Black));
        pgn::write_pgn(&self.game, &PgnHeaders { white: &white, black: &black, date: &date, result })
    }

    fn save_pgn(&mut self) {
        let dir = games_dir();
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let prefix = self.settings.tr().game_file_prefix();
        let name = format!("{prefix}-{}-{:02}{:02}{:02}.pgn", pgn::today().replace('.', "-"), secs / 3600 % 24, secs / 60 % 60, secs % 60);
        let path = dir.join(name);
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, self.pgn_text())) {
            Ok(()) => self.notice = Some(self.settings.tr().saved_to(&path.display().to_string())),
            Err(e) => self.error = Some(self.settings.tr().save_failed(&e.to_string())),
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        // while a text field is focused, keys belong to the text
        if ctx.wants_keyboard_input() {
            return;
        }
        let (left, right, home, end, undo, flip, new, hint) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Home) || i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::End) || i.key_pressed(Key::ArrowDown),
                i.modifiers.command && i.key_pressed(Key::Z),
                i.key_pressed(Key::F) && !i.modifiers.command,
                i.modifiers.command && i.key_pressed(Key::N),
                i.key_pressed(Key::H) && !i.modifiers.command,
            )
        });
        let ply = self.game.ply();
        let current = self.view_ply.unwrap_or(ply);
        if left {
            self.view_ply = Some(current.saturating_sub(1));
        }
        if right && current < ply {
            self.view_ply = (current + 1 < ply).then_some(current + 1);
        }
        if home {
            self.view_ply = Some(0);
        }
        if end {
            self.view_ply = None;
        }
        if self.mode == Mode::Puzzles {
            if hint {
                self.puzzle_hint();
            }
            if flip {
                self.settings.flipped = !self.settings.flipped;
            }
            return;
        }
        if undo {
            self.undo();
        }
        if flip {
            self.settings.flipped = !self.settings.flipped;
        }
        if new {
            self.new_game();
        }
        if hint && self.human_to_move() {
            self.request_hint(ctx);
        }
    }

    fn side_panel(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            board::piece_icon(ui, Piece { color: Color::White, role: Role::Knight }, ui.cursor().min + vec2(14.0, 14.0), 30.0);
            ui.add_space(34.0);
            ui.label(RichText::new(self.settings.tr().app_title()).size(24.0).strong().color(Color32::WHITE));
        });
        ui.add_space(8.0);
        self.mode_switch(ui);
        ui.add_space(8.0);

        if self.mode == Mode::Puzzles {
            self.puzzle_card(ui);
            ui.add_space(8.0);
            self.moves_card(ui);
            return;
        }
        self.status_card(ui);
        ui.add_space(8.0);
        // with a finished game the review replaces the settings, which are not needed anymore
        if self.wants_review_card() {
            self.review_card(ui);
        } else {
            self.players_card(ui);
            ui.add_space(8.0);
            self.time_card(ui);
        }
        ui.add_space(8.0);
        self.controls(ui);
        ui.add_space(8.0);
        if self.settings.show_analysis {
            self.analysis_card(ui);
            ui.add_space(8.0);
        }
        self.moves_card(ui);
    }

    fn mode_switch(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
        ui.horizontal(|ui| {
            for (mode, text) in [(Mode::Play, tr.mode_play()), (Mode::Puzzles, tr.mode_puzzles())] {
                let selected = self.mode == mode;
                let button = egui::Button::selectable(selected, RichText::new(text).size(14.5).strong()).min_size(vec2(width, 32.0));
                if ui.add(button).clicked() && !selected {
                    match mode {
                        Mode::Play => self.leave_puzzles(),
                        Mode::Puzzles => self.enter_puzzles(),
                    }
                }
            }
        });
    }

    fn status_card(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        card(ui, |ui| {
            if let Some(ending) = self.ending() {
                let color = if ending.winner().is_some() { ACCENT } else { Color32::from_rgb(150, 200, 255) };
                ui.label(RichText::new(ending.description(tr)).size(17.0).strong().color(color));
            } else if self.phase == Phase::Setup {
                ui.label(RichText::new(tr.setup_title()).size(16.0).strong());
                ui.label(RichText::new(tr.setup_help()).color(MUTED));
            } else {
                let turn = self.game.current().turn();
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().circle(rect.center(), 6.5, turn.fold_wb(Color32::WHITE, Color32::BLACK), Stroke::new(1.5, MUTED));
                    let check = if self.game.current().is_check() { tr.check_suffix() } else { "" };
                    ui.label(RichText::new(format!("{}{check}", tr.to_move(turn))).size(16.0).strong());
                });
                if let Some(job) = &self.job {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0).color(ACCENT));
                        let name = self.settings.player_name(job.color);
                        ui.label(RichText::new(tr.thinking(&name, job.started.elapsed().as_secs_f32())).color(MUTED));
                    });
                } else if self.paused {
                    ui.label(RichText::new(tr.paused()).color(MUTED));
                }
            }
            if let Some(err) = &self.error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).color(Color32::from_rgb(255, 120, 110)));
            }
            if let Some(notice) = &self.notice {
                ui.add_space(4.0);
                ui.label(RichText::new(notice).color(Color32::from_rgb(140, 210, 150)));
            }
        });
    }

    fn players_card(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        card(ui, |ui| {
            section_title(ui, tr.players());
            ui.add_space(4.0);
            let mut changed = None;
            egui::Grid::new("players").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                for color in Color::ALL {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
                        board::piece_icon(ui, Piece { color, role: Role::King }, rect.center(), 24.0);
                        ui.label(tr.color(color));
                    });
                    let mut kind = self.settings.player(color);
                    egui::ComboBox::from_id_salt(("player", index(color)))
                        .width(170.0)
                        .selected_text(tr.player_kind(kind))
                        .show_ui(ui, |ui| {
                            for k in PlayerKind::ALL {
                                ui.selectable_value(&mut kind, k, tr.player_kind(k));
                            }
                        });
                    if kind != self.settings.player(color) {
                        *self.settings.player_mut(color) = kind;
                        changed = Some(color);
                    }
                    ui.end_row();

                    if kind.has_levels() {
                        ui.label(RichText::new(format!("   {}", tr.level())).color(MUTED));
                        ui.add(egui::Slider::new(self.settings.level_mut(color), 1..=MAX_LEVEL)).on_hover_text(tr.level_help());
                        ui.end_row();
                    }
                }
            });
            if let Some(color) = changed {
                if self.job.as_ref().is_some_and(|j| j.color == color) {
                    self.cancel_job();
                }
                self.error = None;
                self.create_engine(color);
            }
        });
    }

    fn time_card(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        card(ui, |ui| {
            section_title(ui, tr.time());
            ui.add_space(2.0);
            // the time control is chosen while setting up the game
            let setup = self.phase == Phase::Setup;
            ui.add_enabled_ui(setup, |ui| {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.settings.time_mode, TimeMode::PerMove, tr.per_move());
                    ui.radio_value(&mut self.settings.time_mode, TimeMode::Clock, tr.clock());
                });
            });
            match self.settings.time_mode {
                TimeMode::PerMove => {
                    ui.add(egui::Slider::new(&mut self.settings.time_per_move, 0.1..=10.0).logarithmic(true).suffix(tr.seconds_per_move_suffix()).max_decimals(1));
                }
                TimeMode::Clock => {
                    ui.add_enabled_ui(setup, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for preset in CLOCK_PRESETS {
                                let selected = (self.settings.clock_minutes, self.settings.clock_increment) == preset;
                                if ui.selectable_label(selected, format_preset(preset)).clicked() {
                                    (self.settings.clock_minutes, self.settings.clock_increment) = preset;
                                }
                            }
                        });
                        ui.add(egui::Slider::new(&mut self.settings.clock_minutes, 0.5..=60.0).logarithmic(true).suffix(tr.minutes_suffix()).max_decimals(1));
                        ui.add(egui::Slider::new(&mut self.settings.clock_increment, 0.0..=30.0).suffix(tr.increment_suffix()).max_decimals(0));
                    });
                    // this only affects engines and can be changed mid-game
                    if Color::ALL.iter().any(|&c| self.settings.player(c) != PlayerKind::Human) {
                        ui.add_space(2.0);
                        ui.label(RichText::new(tr.engine_max_move()).color(MUTED));
                        ui.add(egui::Slider::new(&mut self.settings.clock_max_move, 0.2..=120.0).logarithmic(true).suffix(tr.seconds_suffix()).max_decimals(1))
                            .on_hover_text(tr.engine_max_move_help());
                    }
                    if setup && !self.clock_restored {
                        self.clock = Clock::new(self.settings.clock_base(), self.game.ply());
                    }
                }
            }
            // engines only: a pause between moves so the game can be followed
            if self.human_count() == 0 {
                ui.add_space(2.0);
                ui.label(RichText::new(tr.pause_between_moves()).color(MUTED));
                ui.add(egui::Slider::new(&mut self.settings.engine_delay, 0.0..=5.0).suffix(tr.seconds_suffix()).max_decimals(1))
                    .on_hover_text(tr.pause_between_moves_help());
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        let width = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
        let button = |text: &str| egui::Button::new(RichText::new(text).size(14.0)).min_size(vec2(width, 34.0));
        let full_width = ui.available_width();
        let full = |text: &str| egui::Button::new(RichText::new(text).size(14.0)).min_size(vec2(full_width, 32.0));

        if self.phase == Phase::Setup {
            let start = egui::Button::new(RichText::new(tr.start()).size(16.0).strong().color(Color32::BLACK))
                .fill(ACCENT)
                .min_size(vec2(ui.available_width(), 38.0));
            if ui.add(start).clicked() {
                self.start_game();
            }
        }
        ui.horizontal(|ui| {
            if ui.add(button(tr.new())).on_hover_text(tr.new_help()).clicked() {
                self.new_game();
            }
            let can_undo = self.game.ply() > 0;
            if ui.add_enabled(can_undo, button(tr.undo())).on_hover_text(tr.undo_help()).clicked() {
                self.undo();
            }
            if ui.add(button(tr.flip())).on_hover_text(tr.flip_help()).clicked() {
                self.settings.flipped = !self.settings.flipped;
            }
        });

        if self.phase == Phase::Playing && self.ending().is_none() {
            if self.human_to_move() && self.view_ply.is_none() {
                let thinking = self.hint_job.is_some();
                let text = if thinking { tr.hint_busy() } else { tr.hint() };
                if ui.add_enabled(!thinking, full(text)).on_hover_text(tr.hint_help()).clicked() {
                    self.request_hint(ui.ctx());
                }
            }
            if self.engines.iter().any(Option::is_some) || self.settings.time_mode == TimeMode::Clock {
                let text = if self.paused { tr.resume() } else { tr.pause() };
                if ui.add(full(text)).clicked() {
                    self.toggle_pause();
                }
            }
        }
    }

    fn moves_card(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, tr.moves());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ply = self.game.ply();
                    let current = self.view_ply.unwrap_or(ply);
                    let nav = |ui: &mut Ui, text: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::new(text).small()).clicked();
                    if nav(ui, "⏭", current < ply) {
                        self.view_ply = None;
                    }
                    if nav(ui, "▶", current < ply) {
                        self.view_ply = (current + 1 < ply).then_some(current + 1);
                    }
                    if nav(ui, "◀", current > 0) {
                        self.view_ply = Some(current - 1);
                    }
                    if nav(ui, "⏮", current > 0) {
                        self.view_ply = Some(0);
                    }
                });
            });
            ui.add_space(4.0);

            let sans = self.game.sans().to_vec();
            // move judgements, when the game has been reviewed
            let review: Option<Vec<Option<chess_rs::review::Judgement>>> = self.current_review().map(|r| r.moves.iter().map(|m| m.judgement).collect());
            let current = self.view_ply.unwrap_or(sans.len());
            // if the game starts with Black to move, the first move goes in the right column
            let offset = usize::from(self.game.start().turn() == Color::Black);
            let first_number = self.game.start().fullmoves().get() as usize;
            let scroll = std::mem::take(&mut self.scroll_moves);
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 4.0).show(ui, |ui| {
                if sans.is_empty() {
                    ui.label(RichText::new(tr.no_moves()).color(MUTED).italics());
                }
                egui::Grid::new("moves").num_columns(3).striped(true).min_col_width(30.0).spacing(vec2(6.0, 4.0)).show(ui, |ui| {
                    let rows = (sans.len() + offset).div_ceil(2);
                    for row in 0..rows {
                        ui.label(RichText::new(format!("{}.", first_number + row)).color(MUTED).monospace());
                        for col in 0..2 {
                            let Some(i) = (row * 2 + col).checked_sub(offset).filter(|&i| i < sans.len()) else {
                                ui.label("…");
                                continue;
                            };
                            let ply = i + 1;
                            let judgement = review.as_ref().and_then(|r| r.get(i).copied().flatten());
                            let text = match judgement {
                                Some(j) => RichText::new(format!("{}{}", sans[i], j.symbol())).monospace().size(14.5).color(judgement_color(j)),
                                None => RichText::new(&sans[i]).monospace().size(14.5),
                            };
                            let response = ui.add_sized(vec2(84.0, 20.0), egui::Button::selectable(ply == current, text));
                            if response.clicked() {
                                self.view_ply = (ply < sans.len()).then_some(ply);
                            }
                            if scroll && ply == sans.len() {
                                response.scroll_to_me(Some(Align::BOTTOM));
                            }
                        }
                        ui.end_row();
                    }
                });
            });
        });
    }

    fn player_line(&self, ui: &mut Ui, color: Color) {
        let tr = self.settings.tr();
        let thinking = self.job.as_ref().is_some_and(|j| j.color == color);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), egui::Sense::hover());
            board::piece_icon(ui, Piece { color, role: Role::King }, rect.center(), 26.0);
            ui.label(RichText::new(self.settings.player_name(color)).size(15.5).strong().color(Color32::WHITE));
            if thinking {
                ui.add(egui::Spinner::new().size(13.0).color(ACCENT));
            }
            if let Some(info) = &self.info[index(color)] {
                let mut parts = Vec::new();
                if let Some(score) = info.score {
                    parts.push(format_score(color.fold_wb(score, score.negate())));
                }
                if let Some(d) = info.depth {
                    parts.push(tr.depth(d));
                }
                if let Some(it) = info.iterations {
                    parts.push(tr.iterations(&format_count(it)));
                }
                ui.label(RichText::new(parts.join("  ·  ")).color(MUTED).size(13.0));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.settings.time_mode == TimeMode::Clock {
                    clock_widget(ui, self.clock.remaining[index(color)], self.clock_running() && self.game.current().turn() == color);
                }
                captured_pieces(ui, self.game.position_at(self.view_ply.unwrap_or(self.game.ply())), color);
            });
        });
    }

    fn board_area(&mut self, ui: &mut Ui) {
        // space left below the menus
        let area = ui.available_rect_before_wrap();
        let avail = area.size();
        let line_h = 34.0;
        let bar_w = if self.settings.show_eval_bar { 22.0 } else { 0.0 };
        let gap = 10.0;
        let size = (avail.y - 2.0 * line_h - 2.0 * gap).min(avail.x - bar_w - gap).max(200.0);
        let total = vec2(size + bar_w + gap, size + 2.0 * line_h + 2.0 * gap);
        let origin = area.center() - total / 2.0;

        // in puzzles the solver's side is at the bottom (the flip key inverts it)
        let flipped = match self.puzzle_solver() {
            Some(solver) if self.mode == Mode::Puzzles => (solver == Color::Black) != self.settings.flipped,
            _ => self.settings.flipped,
        };
        let (top, bottom) = if flipped { (Color::White, Color::Black) } else { (Color::Black, Color::White) };
        let board_rect = egui::Rect::from_min_size(origin + vec2(bar_w + gap, line_h + gap), Vec2::splat(size));

        let top_rect = egui::Rect::from_min_size(origin + vec2(bar_w + gap, 0.0), vec2(size, line_h));
        ui.scope_builder(egui::UiBuilder::new().max_rect(top_rect), |ui| self.player_line(ui, top));
        let bottom_rect = egui::Rect::from_min_size(board_rect.left_bottom() + vec2(0.0, gap), vec2(size, line_h));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bottom_rect), |ui| self.player_line(ui, bottom));

        if self.settings.show_eval_bar {
            let bar = egui::Rect::from_min_size(egui::pos2(origin.x, board_rect.top()), vec2(bar_w, size));
            // no evaluation in puzzles: it would give the answer away
            let eval = if self.mode == Mode::Puzzles { None } else { self.eval };
            eval_bar(ui, bar, eval, flipped);
        }

        // board shadow
        ui.painter().rect_filled(board_rect.translate(vec2(0.0, 6.0)).expand(2.0), CornerRadius::same(6), Color32::from_black_alpha(90));

        let live = self.view_ply.is_none();
        let ply = self.view_ply.unwrap_or(self.game.ply());
        let pos = self.game.position_at(ply).clone();
        let last_move = ply.checked_sub(1).map(|i| self.game.moves()[i]);
        let ending = self.ending();
        let playing = live && self.phase == Phase::Playing && ending.is_none();
        let human = match self.mode {
            Mode::Play => Color::ALL.into_iter().find(|&c| self.settings.player(c) == PlayerKind::Human && c == pos.turn()),
            Mode::Puzzles => self.puzzle_solver().filter(|&c| c == pos.turn() && self.puzzle_accepts_moves()),
        };
        let playing = playing || (self.mode == Mode::Puzzles && live);

        let (mut arrows, review_label) = if self.mode == Mode::Play { self.review_annotation(ply) } else { (Vec::new(), None) };
        arrows.extend(self.puzzle_arrows());
        if let Some(best) = self.analysis_arrow() {
            arrows.push((best, ANALYSIS_ARROW));
        }
        if let Some(hint) = self.hint.as_ref().filter(|h| live && h.ply == self.game.ply()) {
            arrows.push((hint.mv, HINT_ARROW));
        }
        if let Some(job) = self.job.as_ref().filter(|j| live && self.settings.show_engine_arrow && j.ply == self.game.ply()) {
            if let Some(best) = self.info[index(job.color)].as_ref().and_then(|i| i.best) {
                arrows.push((best, ENGINE_ARROW));
            }
        }

        let opts = BoardOptions {
            flipped,
            theme: self.settings.theme,
            show_coordinates: self.settings.show_coordinates,
            show_legal_moves: self.settings.show_legal_moves,
            interactive: if playing && !self.paused { human } else { None },
            arrows,
        };
        if let Some(m) = board::show(ui, board_rect, &pos, last_move, &opts, &mut self.board) {
            match self.mode {
                Mode::Play => self.play_move(m, false),
                Mode::Puzzles => self.puzzle_move(m),
            }
        }

        if let Some(text) = review_label {
            let galley = ui.painter().layout_no_wrap(text, FontId::proportional(13.5), Color32::WHITE);
            let label = egui::Rect::from_min_size(board_rect.left_bottom() + vec2(8.0, -36.0), galley.size() + vec2(16.0, 10.0));
            ui.painter().rect_filled(label, CornerRadius::same(6), Color32::from_black_alpha(190));
            ui.painter().galley(label.min + vec2(8.0, 5.0), galley, Color32::WHITE);
        }

        if self.mode == Mode::Puzzles {
            return;
        }
        if !live {
            let label = egui::Rect::from_min_size(board_rect.left_top() + vec2(8.0, 8.0), vec2(170.0, 26.0));
            ui.painter().rect_filled(label, CornerRadius::same(6), Color32::from_black_alpha(170));
            let text = self.settings.tr().reviewing(ply);
            ui.painter().text(label.center(), Align2::CENTER_CENTER, text, FontId::proportional(13.5), Color32::WHITE);
        }

        if live && self.phase == Phase::Setup && ending.is_none() {
            self.setup_banner(ui, board_rect);
        } else if let Some(ending) = ending.filter(|_| live && !self.board.is_animating()) {
            self.game_over_banner(ui, board_rect, ending);
        }
    }

    fn setup_banner(&mut self, ui: &mut Ui, board_rect: egui::Rect) {
        ui.painter().rect_filled(board_rect, CornerRadius::ZERO, Color32::from_black_alpha(80));
        let rect = egui::Rect::from_center_size(board_rect.center(), vec2((board_rect.width() * 0.6).max(280.0), 128.0));
        let painter = ui.painter();
        painter.rect_filled(rect.translate(vec2(0.0, 4.0)), CornerRadius::same(14), Color32::from_black_alpha(120));
        painter.rect_filled(rect, CornerRadius::same(14), Color32::from_rgba_unmultiplied(28, 29, 34, 240));
        painter.rect_stroke(rect, CornerRadius::same(14), Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        let tr = self.settings.tr();
        let white = self.settings.player_name(Color::White);
        let black = self.settings.player_name(Color::Black);
        painter.text(rect.center_top() + vec2(0.0, 24.0), Align2::CENTER_CENTER, tr.white_vs_black(&white, &black), FontId::proportional(17.0), Color32::WHITE);
        let time = match self.settings.time_mode {
            TimeMode::PerMove => tr.engines_per_move(self.settings.time_per_move),
            TimeMode::Clock => tr.clock_label(&format_preset((self.settings.clock_minutes, self.settings.clock_increment))),
        };
        painter.text(rect.center_top() + vec2(0.0, 48.0), Align2::CENTER_CENTER, time, FontId::proportional(13.5), MUTED);
        let button = egui::Rect::from_center_size(rect.center_bottom() - vec2(0.0, 30.0), vec2(160.0, 36.0));
        let start = egui::Button::new(RichText::new(tr.start()).size(16.0).strong().color(Color32::BLACK)).fill(ACCENT);
        if ui.put(button, start).clicked() {
            self.start_game();
        }
    }

    fn game_over_banner(&mut self, ui: &mut Ui, board_rect: egui::Rect, ending: Ending) {
        let rect = egui::Rect::from_center_size(board_rect.center(), vec2((board_rect.width() * 0.62).max(280.0), 130.0));
        let painter = ui.painter();
        painter.rect_filled(rect.translate(vec2(0.0, 4.0)), CornerRadius::same(14), Color32::from_black_alpha(120));
        painter.rect_filled(rect, CornerRadius::same(14), Color32::from_rgba_unmultiplied(28, 29, 34, 240));
        painter.rect_stroke(rect, CornerRadius::same(14), Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        let tr = self.settings.tr();
        let title = match ending.winner() {
            Some(c) => tr.wins(c),
            None => tr.draw().to_string(),
        };
        painter.text(rect.center_top() + vec2(0.0, 26.0), Align2::CENTER_CENTER, title, FontId::proportional(24.0), Color32::WHITE);
        painter.text(rect.center_top() + vec2(0.0, 54.0), Align2::CENTER_CENTER, ending.description(tr), FontId::proportional(14.0), MUTED);
        let button = egui::Rect::from_center_size(rect.center_bottom() - vec2(0.0, 28.0), vec2(150.0, 32.0));
        if ui.put(button, egui::Button::new(RichText::new(tr.new_game()).size(15.0).strong())).clicked() {
            self.new_game();
        }
    }

    fn top_menus(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        ui.horizontal(|ui| {
            ui.menu_button(tr.options(), |ui| {
                ui.label(RichText::new(tr.language()).color(MUTED));
                for language in Language::ALL {
                    ui.radio_value(&mut self.settings.language, Some(language), language.native_name());
                }
                ui.separator();
                ui.label(RichText::new(tr.board()).color(MUTED));
                for theme in BoardTheme::ALL {
                    ui.radio_value(&mut self.settings.theme, theme, tr.theme(theme));
                }
                ui.separator();
                ui.checkbox(&mut self.settings.show_coordinates, tr.coordinates());
                ui.checkbox(&mut self.settings.show_legal_moves, tr.show_legal_moves());
                ui.checkbox(&mut self.settings.show_eval_bar, tr.eval_bar());
                ui.checkbox(&mut self.settings.show_engine_arrow, tr.engine_arrow());
                ui.checkbox(&mut self.settings.show_analysis, tr.live_analysis());
                ui.checkbox(&mut self.settings.sound, tr.sounds());
            });
            ui.menu_button(tr.game_menu(), |ui| {
                if ui.add_enabled(self.game.ply() > 0 && self.mode == Mode::Play, egui::Button::new(tr.menu_review())).clicked() {
                    self.start_review(ui.ctx());
                    ui.close();
                }
                ui.separator();
                if ui.button(tr.copy_fen()).clicked() {
                    self.copy_fen(ui.ctx());
                    ui.close();
                }
                if ui.button(tr.copy_pgn()).clicked() {
                    self.copy_pgn(ui.ctx());
                    ui.close();
                }
                if ui.button(tr.save_pgn()).on_hover_text(games_dir().display().to_string()).clicked() {
                    self.save_pgn();
                    ui.close();
                }
                ui.separator();
                if ui.button(tr.load_menu()).clicked() {
                    self.open_load_dialog();
                    ui.close();
                }
            });
        });
    }

    fn toggle_pause(&mut self) {
        let can_pause = self.engines.iter().any(Option::is_some) || self.settings.time_mode == TimeMode::Clock;
        if self.phase != Phase::Playing || self.ending().is_some() || !can_pause {
            return;
        }
        self.paused = !self.paused;
        if self.paused {
            self.cancel_job();
        }
    }

    fn copy_fen(&mut self, ctx: &egui::Context) {
        let ply = self.view_ply.unwrap_or(self.game.ply());
        ctx.copy_text(pgn::to_fen(self.game.position_at(ply)));
        self.notice = Some(self.settings.tr().fen_copied().into());
    }

    fn copy_pgn(&mut self, ctx: &egui::Context) {
        ctx.copy_text(self.pgn_text());
        self.notice = Some(self.settings.tr().pgn_copied().into());
    }

    fn open_load_dialog(&mut self) {
        self.io = IoDialog { open: true, ..Default::default() };
    }

    #[cfg(target_os = "macos")]
    fn menu_state(&self) -> MenuState {
        MenuState {
            language: self.settings.language.unwrap_or(Language::English),
            theme: self.settings.theme,
            coordinates: self.settings.show_coordinates,
            legal_moves: self.settings.show_legal_moves,
            eval_bar: self.settings.show_eval_bar,
            engine_arrow: self.settings.show_engine_arrow,
            analysis: self.settings.show_analysis,
            sound: self.settings.sound,
            puzzles: self.mode == Mode::Puzzles,
        }
    }

    /// Runs what the user asked for from the native menu bar.
    #[cfg(target_os = "macos")]
    fn run_menu_action(&mut self, action: MenuAction, ctx: &egui::Context) {
        // game actions do not apply while solving puzzles
        let game_action = matches!(
            action,
            MenuAction::NewGame | MenuAction::Start | MenuAction::Undo | MenuAction::Hint | MenuAction::TogglePause | MenuAction::ReviewGame
        );
        if game_action && self.mode == Mode::Puzzles {
            if action == MenuAction::Hint {
                self.puzzle_hint();
            }
            return;
        }
        match action {
            MenuAction::ReviewGame => self.start_review(ctx),
            MenuAction::TogglePuzzles => match self.mode {
                Mode::Play => self.enter_puzzles(),
                Mode::Puzzles => self.leave_puzzles(),
            },
            MenuAction::ToggleAnalysis => self.settings.show_analysis ^= true,
            MenuAction::ToggleSound => self.settings.sound ^= true,
            MenuAction::NewGame => self.new_game(),
            MenuAction::Start => {
                if self.phase == Phase::Setup && self.ending().is_none() {
                    self.start_game();
                }
            }
            // Cmd+Z inside the load dialog's text field is for the text, not for the game
            MenuAction::Undo => {
                if self.game.ply() > 0 && !ctx.wants_keyboard_input() {
                    self.undo();
                }
            }
            MenuAction::Hint => {
                if self.human_to_move() {
                    self.request_hint(ctx);
                }
            }
            MenuAction::TogglePause => self.toggle_pause(),
            MenuAction::Flip => self.settings.flipped = !self.settings.flipped,
            MenuAction::CopyFen => self.copy_fen(ctx),
            MenuAction::CopyPgn => self.copy_pgn(ctx),
            MenuAction::SavePgn => self.save_pgn(),
            MenuAction::Load => self.open_load_dialog(),
            MenuAction::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            MenuAction::Language(language) => self.settings.language = Some(language),
            MenuAction::Theme(theme) => self.settings.theme = theme,
            MenuAction::ToggleCoordinates => self.settings.show_coordinates ^= true,
            MenuAction::ToggleLegalMoves => self.settings.show_legal_moves ^= true,
            MenuAction::ToggleEvalBar => self.settings.show_eval_bar ^= true,
            MenuAction::ToggleEngineArrow => self.settings.show_engine_arrow ^= true,
        }
    }

    fn io_dialog(&mut self, ctx: &egui::Context) {
        if !self.io.open {
            return;
        }
        let tr = self.settings.tr();
        let mut open = true;
        let mut loaded = None;
        egui::Window::new(tr.load_title())
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(RichText::new(tr.load_help()).color(MUTED));
                ui.add(egui::TextEdit::multiline(&mut self.io.text).desired_rows(10).desired_width(f32::INFINITY).code_editor());
                if let Some(err) = &self.io.error {
                    ui.label(RichText::new(err).color(Color32::from_rgb(255, 120, 110)));
                }
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(tr.load()).strong()).clicked() {
                        match pgn::read_game(&self.io.text) {
                            Ok(game) => loaded = Some(game),
                            Err(e) => self.io.error = Some(tr.pgn_error(&e)),
                        }
                    }
                    if ui.button(tr.cancel()).clicked() {
                        self.io.open = false;
                    }
                });
            });
        if let Some(game) = loaded {
            let plies = game.ply();
            self.load_game(game);
            self.notice = Some(tr.game_loaded(plies));
            self.io.open = false;
        }
        self.io.open &= open;
    }
}

fn clock_widget(ui: &mut Ui, remaining: Duration, running: bool) {
    let low = remaining < Duration::from_secs(10);
    let (fill, text_color) = match (running, low) {
        (true, true) => (Color32::from_rgb(200, 60, 50), Color32::WHITE),
        (true, false) => (ACCENT, Color32::BLACK),
        (false, _) => (Color32::from_rgb(54, 56, 64), if low { Color32::from_rgb(255, 120, 110) } else { Color32::WHITE }),
    };
    Frame::new().fill(fill).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
        ui.label(RichText::new(format_clock(remaining)).monospace().size(17.0).strong().color(text_color));
    });
}

/// Vertical evaluation bar (White at the bottom unless the board is flipped).
fn eval_bar(ui: &Ui, rect: egui::Rect, eval: Option<Score>, flipped: bool) {
    let painter = ui.painter();
    let white_share = match eval {
        Some(Score::Cp(cp)) => 0.5 + 0.5 * (cp as f32 / 600.0).tanh(),
        Some(Score::Mate(n)) => {
            if n > 0 {
                1.0
            } else {
                0.0
            }
        }
        None => 0.5,
    };
    painter.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(52, 52, 56));
    let white_h = rect.height() * white_share;
    let white_rect = if flipped {
        egui::Rect::from_min_size(rect.min, vec2(rect.width(), white_h))
    } else {
        egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - white_h), rect.max)
    };
    painter.rect_filled(white_rect, CornerRadius::same(4), Color32::from_rgb(238, 238, 238));
    painter.line_segment([rect.left_center(), rect.right_center()], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 80, 80, 140)));
    if let Some(score) = eval {
        let text = format_score(score);
        let white_ahead = white_share >= 0.5;
        // the label goes at the end of the side that is ahead
        let at_bottom = white_ahead != flipped;
        let (pos, align) = if at_bottom {
            (rect.center_bottom() - vec2(0.0, 4.0), Align2::CENTER_BOTTOM)
        } else {
            (rect.center_top() + vec2(0.0, 4.0), Align2::CENTER_TOP)
        };
        let color = if white_ahead { Color32::from_rgb(40, 40, 44) } else { Color32::from_rgb(230, 230, 230) };
        let short = text.trim_start_matches('+');
        painter.text(pos, align, short, FontId::proportional(10.0), color);
    }
}

/// Pieces captured by `color` and material advantage.
fn captured_pieces(ui: &mut Ui, pos: &shakmaty::Chess, color: Color) {
    const START: [(Role, i32); 5] = [(Role::Pawn, 8), (Role::Knight, 2), (Role::Bishop, 2), (Role::Rook, 2), (Role::Queen, 1)];
    let board = pos.board();
    let value = |role: Role| match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    };
    let material = |c: Color| START.iter().map(|&(r, _)| (board.by_piece(Piece { color: c, role: r }).count() as i32) * value(r)).sum::<i32>();
    let advantage = material(color) - material(!color);

    // in right_to_left the first item ends up on the right
    if advantage > 0 {
        ui.label(RichText::new(format!("+{advantage}")).color(MUTED).strong());
    }
    let size = 20.0;
    for &(role, count) in START.iter().rev() {
        let missing = (count - board.by_piece(Piece { color: !color, role }).count() as i32).max(0);
        for _ in 0..missing {
            let (rect, _) = ui.allocate_exact_size(vec2(size * 0.62, size), egui::Sense::hover());
            board::piece_icon(ui, Piece { color: !color, role }, rect.center(), size);
        }
    }
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.5));
        style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        let v = &mut style.visuals;
        v.panel_fill = PANEL_BG;
        v.window_fill = CARD_BG;
        v.extreme_bg_color = Color32::from_rgb(24, 25, 29);
        v.faint_bg_color = Color32::from_rgb(48, 50, 57);
        v.selection.bg_fill = Color32::from_rgb(120, 92, 30);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.slider_trailing_fill = true;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(7);
        }
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(54, 56, 64);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(68, 71, 80);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(84, 88, 98);
    });
}

impl eframe::App for ChessApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick_clock();
        self.poll_engine();
        self.poll_hint();
        self.poll_review();
        self.handle_keys(ctx);
        self.maybe_start_engine(ctx);
        self.update_puzzle(ctx);
        self.update_analysis(ctx);
        if self.job.is_some() || self.hint_job.is_some() || self.review_job.is_some() || self.clock_running() {
            // refreshes the "thinking" timer and the clock
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        egui::SidePanel::right("panel")
            .exact_width(360.0)
            .resizable(false)
            .frame(Frame::new().fill(PANEL_BG).inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                // the cards can be taller than the window: the whole panel scrolls
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.side_panel(ui));
            });

        egui::CentralPanel::default()
            .frame(Frame::new().fill(APP_BG).inner_margin(Margin::same(18)))
            .show(ctx, |ui| {
                // on macOS the menus are in the system menu bar; elsewhere they take their own
                // row inside the window and the board goes below
                if !cfg!(target_os = "macos") {
                    self.top_menus(ui);
                    ui.add_space(8.0);
                }
                self.board_area(ui);
            });

        self.io_dialog(ctx);

        let title = self.settings.tr().app_title();
        if self.title != title {
            self.title = title.to_string();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.title.clone()));
        }

        #[cfg(target_os = "macos")]
        if let Some(menu) = &self.native_menu {
            for action in menu.actions() {
                self.run_menu_action(action, ctx);
            }
            let state = self.menu_state();
            if let Some(menu) = &mut self.native_menu {
                menu.sync(state);
            }
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
        // the game in progress (the one in Play mode, even while solving puzzles)
        let (game, clock) = self.play_game();
        let saved = SavedGame { pgn: pgn::write_pgn(game, &PgnHeaders { white: "", black: "", date: "", result: "*" }), clock_ms: clock.remaining.map(|d| d.as_millis() as u64) };
        eframe::set_value(storage, SAVED_GAME_KEY, &saved);
    }
}
