//! Puzzle mode: the player finds the best move; the opponent's replies are played automatically.

use std::time::{Duration, Instant};

use chess_rs::game::Game;
use chess_rs::puzzle::{Puzzle, parse_collection, BUNDLED};
use eframe::egui::{self, Color32, RichText, Ui};
use shakmaty::{Color, Move, Position};

use super::{ACCENT, ChessApp, Clock, Mode, MUTED, Phase, card, section_title};
use crate::ui::review_view::judgement_color;
use crate::ui::sound::Sound;
use chess_rs::review::Judgement;

/// Pause before the opponent's reply, so the player sees their move first.
const REPLY_DELAY: Duration = Duration::from_millis(600);
const HINT_ARROW: Color32 = Color32::from_rgba_premultiplied(40, 150, 70, 200);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Solving,
    /// The last attempt was wrong; the player can try again.
    Wrong,
    Solved,
    /// The solution is being shown (or was shown).
    Revealed,
}

struct Current {
    index: usize,
    /// Next move of the solution to play.
    step: usize,
    status: Status,
    /// Any mistake, hint or revealed solution: it no longer counts as solved.
    failed: bool,
    hint: bool,
    /// When to play the next automatic move (the opponent's reply, or the solution when revealed).
    next_auto: Option<Instant>,
}

/// The game in progress, kept aside while solving puzzles.
struct PlayStash {
    game: Game,
    phase: Phase,
    clock: Clock,
    flag: Option<Color>,
    view_ply: Option<usize>,
    paused: bool,
}

pub(super) struct PuzzleState {
    collection: Vec<Puzzle>,
    current: Option<Current>,
    stash: Option<PlayStash>,
}

impl Default for PuzzleState {
    fn default() -> Self {
        // the bundled collection is checked by the tests, so it always parses
        PuzzleState { collection: parse_collection(BUNDLED).unwrap_or_default(), current: None, stash: None }
    }
}

impl ChessApp {
    pub(super) fn enter_puzzles(&mut self) {
        if self.mode == Mode::Puzzles || self.puzzles.collection.is_empty() {
            return;
        }
        self.cancel_job();
        self.cancel_hint();
        self.puzzles.stash = Some(PlayStash {
            game: std::mem::take(&mut self.game),
            phase: self.phase,
            clock: std::mem::replace(&mut self.clock, Clock::new(Duration::ZERO, 0)),
            flag: self.flag.take(),
            view_ply: self.view_ply.take(),
            paused: self.paused,
        });
        self.mode = Mode::Puzzles;
        self.start_puzzle(self.settings.puzzle_index);
    }

    pub(super) fn leave_puzzles(&mut self) {
        if self.mode != Mode::Puzzles {
            return;
        }
        self.puzzles.current = None;
        if let Some(stash) = self.puzzles.stash.take() {
            self.game = stash.game;
            self.phase = stash.phase;
            self.clock = stash.clock;
            self.flag = stash.flag;
            self.view_ply = stash.view_ply;
            self.paused = stash.paused;
        }
        self.board.clear_selection();
        self.eval = None;
        self.mode = Mode::Play;
        self.last_move_at = Instant::now();
    }

    /// The game in Play mode (stashed while in puzzles), to save it.
    pub(super) fn play_game(&self) -> (&Game, &Clock) {
        match &self.puzzles.stash {
            Some(stash) => (&stash.game, &stash.clock),
            None => (&self.game, &self.clock),
        }
    }

    fn start_puzzle(&mut self, index: usize) {
        let count = self.puzzles.collection.len();
        let index = index % count;
        self.game = Game::new(self.puzzles.collection[index].start.clone());
        self.phase = Phase::Playing;
        self.flag = None;
        self.view_ply = None;
        self.board.clear_selection();
        self.settings.puzzle_index = index;
        self.puzzles.current = Some(Current { index, step: 0, status: Status::Solving, failed: false, hint: false, next_auto: None });
    }

    fn puzzle(&self) -> Option<(&Puzzle, &Current)> {
        let current = self.puzzles.current.as_ref()?;
        Some((&self.puzzles.collection[current.index], current))
    }

    /// Color the player solves with (the side to move at the start of the puzzle).
    pub(super) fn puzzle_solver(&self) -> Option<Color> {
        self.puzzle().map(|(p, _)| p.start.turn())
    }

    /// Whether the player may move now.
    pub(super) fn puzzle_accepts_moves(&self) -> bool {
        self.puzzle().is_some_and(|(_, c)| matches!(c.status, Status::Solving | Status::Wrong) && c.next_auto.is_none())
    }

    fn count_failure(&mut self) {
        if let Some(current) = &mut self.puzzles.current {
            if !current.failed {
                current.failed = true;
                self.settings.puzzles_failed += 1;
            }
        }
    }

    /// A move made by the player on the board.
    pub(super) fn puzzle_move(&mut self, m: Move) {
        let Some((puzzle, current)) = self.puzzle() else { return };
        let (step, correct) = (current.step, puzzle.is_correct(self.game.current(), current.step, m));
        let total = puzzle.solution.len();
        if !correct {
            self.count_failure();
            if let Some(current) = &mut self.puzzles.current {
                current.status = Status::Wrong;
            }
            self.sounds_play(Sound::Wrong);
            return;
        }
        self.play_move(m, false);
        let current = self.puzzles.current.as_mut().expect("a puzzle is in progress");
        current.step = step + 1;
        current.hint = false;
        if current.step >= total {
            current.status = Status::Solved;
            if !current.failed {
                self.settings.puzzles_solved += 1;
            }
            self.sounds_play(Sound::Correct);
        } else {
            current.status = Status::Solving;
            current.next_auto = Some(Instant::now() + REPLY_DELAY);
        }
    }

    /// Plays the automatic moves when their time comes.
    pub(super) fn update_puzzle(&mut self, ctx: &egui::Context) {
        let Some((puzzle, current)) = self.puzzle() else { return };
        let Some(at) = current.next_auto else { return };
        let wait = at.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        let (m, total, revealed) = (puzzle.solution[current.step], puzzle.solution.len(), current.status == Status::Revealed);
        self.play_move(m, true);
        let current = self.puzzles.current.as_mut().expect("a puzzle is in progress");
        current.step += 1;
        // a revealed solution keeps playing itself; otherwise it is the player's turn again
        current.next_auto = (revealed && current.step < total).then(|| Instant::now() + REPLY_DELAY);
    }

    fn reveal_solution(&mut self) {
        self.count_failure();
        if let Some(current) = &mut self.puzzles.current {
            current.status = Status::Revealed;
            current.next_auto = Some(Instant::now());
        }
    }

    fn next_puzzle(&mut self) {
        let next = self.puzzles.current.as_ref().map_or(self.settings.puzzle_index, |c| c.index + 1);
        self.start_puzzle(next);
    }

    fn retry_puzzle(&mut self) {
        if let Some(index) = self.puzzles.current.as_ref().map(|c| c.index) {
            self.start_puzzle(index);
        }
    }

    pub(super) fn puzzle_hint(&mut self) {
        if self.puzzle_accepts_moves() {
            self.count_failure();
            if let Some(current) = &mut self.puzzles.current {
                current.hint = true;
            }
        }
    }

    /// Hint arrow: the next move of the solution.
    pub(super) fn puzzle_arrows(&self) -> Vec<(Move, Color32)> {
        match self.puzzle() {
            Some((puzzle, current)) if current.hint && self.puzzle_accepts_moves() => vec![(puzzle.solution[current.step], HINT_ARROW)],
            _ => Vec::new(),
        }
    }

    pub(super) fn puzzle_card(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        let Some((puzzle, current)) = self.puzzle() else { return };
        let (theme, status, index, solver) = (puzzle.theme, current.status, current.index, puzzle.start.turn());
        let total = self.puzzles.collection.len();
        let accepts = self.puzzle_accepts_moves();
        let (solved, failed) = (self.settings.puzzles_solved, self.settings.puzzles_failed);
        let mut action = None;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, &tr.puzzle_number(index + 1, total));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tr.puzzle_theme(theme)).color(ACCENT).strong());
                });
            });
            ui.add_space(4.0);
            ui.label(RichText::new(tr.find_best_move(solver)).size(15.5).strong());
            let (message, color) = match status {
                Status::Solving if current_step_done(self) => (Some(tr.puzzle_correct()), Color32::from_rgb(140, 210, 150)),
                Status::Solving => (None, MUTED),
                Status::Wrong => (Some(tr.puzzle_wrong()), judgement_color(Judgement::Mistake)),
                Status::Solved => (Some(tr.puzzle_solved()), Color32::from_rgb(140, 210, 150)),
                Status::Revealed => (Some(tr.puzzle_revealed()), MUTED),
            };
            if let Some(message) = message {
                ui.label(RichText::new(message).color(color).strong());
            }
            ui.add_space(6.0);
            let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            let button = |text: &str| egui::Button::new(RichText::new(text).size(14.0)).min_size(egui::vec2(width, 32.0));
            ui.horizontal(|ui| {
                if matches!(status, Status::Solved | Status::Revealed) {
                    if ui.add(button(tr.retry())).clicked() {
                        action = Some(PuzzleAction::Retry);
                    }
                    let next = egui::Button::new(RichText::new(tr.next_puzzle()).size(14.0).strong().color(Color32::BLACK))
                        .fill(ACCENT)
                        .min_size(egui::vec2(width, 32.0));
                    if ui.add(next).clicked() {
                        action = Some(PuzzleAction::Next);
                    }
                } else {
                    if ui.add_enabled(accepts, button(tr.hint())).clicked() {
                        action = Some(PuzzleAction::Hint);
                    }
                    if ui.add_enabled(accepts, button(tr.show_solution())).clicked() {
                        action = Some(PuzzleAction::Reveal);
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new(tr.puzzle_stats(solved, failed)).color(MUTED).size(13.0));
        });
        match action {
            Some(PuzzleAction::Retry) => self.retry_puzzle(),
            Some(PuzzleAction::Next) => self.next_puzzle(),
            Some(PuzzleAction::Hint) => self.puzzle_hint(),
            Some(PuzzleAction::Reveal) => self.reveal_solution(),
            None => {}
        }
    }
}

/// After a correct move in a multi-move puzzle (the opponent has replied or is about to).
fn current_step_done(app: &ChessApp) -> bool {
    app.puzzle().is_some_and(|(_, c)| c.step > 0)
}

enum PuzzleAction {
    Retry,
    Next,
    Hint,
    Reveal,
}
