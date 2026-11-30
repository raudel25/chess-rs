//! Post-game review in the interface: runs the review on another thread and shows the result.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::Arc;
use std::time::Duration;

use chess_rs::review::{GameReview, review_game};
use eframe::egui::{self, Color32, RichText, Ui};
use shakmaty::san::San;
use shakmaty::Move;

use super::{ChessApp, MUTED, card, section_title};
use crate::ui::review_view;

/// Search time per position: a 40-move game takes about 20 seconds.
const TIME_PER_POSITION: Duration = Duration::from_millis(250);
const BEST_ARROW: Color32 = Color32::from_rgba_premultiplied(40, 150, 70, 200);
const PLAYED_ARROW: Color32 = Color32::from_rgba_premultiplied(190, 60, 50, 170);

enum ReviewMsg {
    Progress(usize, usize),
    Done(Option<GameReview>),
}

pub(super) struct ReviewJob {
    rx: Receiver<ReviewMsg>,
    stop: Arc<AtomicBool>,
    progress: (usize, usize),
}

impl Drop for ReviewJob {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A finished review and the moves it belongs to (it is only valid for that game).
pub(super) struct ReviewState {
    review: GameReview,
    moves: Vec<Move>,
}

impl ChessApp {
    pub(super) fn start_review(&mut self, ctx: &egui::Context) {
        if self.review_job.is_some() || self.game.ply() == 0 || self.current_review().is_some() {
            return;
        }
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (game, thread_stop, ctx) = (self.game.clone(), stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let progress_ctx = ctx.clone();
            let review = review_game(&game, TIME_PER_POSITION, &thread_stop, &mut |done, total| {
                let _ = progress_tx.send(ReviewMsg::Progress(done, total));
                progress_ctx.request_repaint();
            });
            let _ = tx.send(ReviewMsg::Done(review));
            ctx.request_repaint();
        });
        self.review_job = Some(ReviewJob { rx, stop, progress: (0, self.game.ply() + 1) });
    }

    pub(super) fn poll_review(&mut self) {
        let Some(job) = &mut self.review_job else { return };
        loop {
            match job.rx.try_recv() {
                Ok(ReviewMsg::Progress(done, total)) => job.progress = (done, total),
                Ok(ReviewMsg::Done(review)) => {
                    // the game may have changed while it was being reviewed
                    self.review = review.map(|review| ReviewState { review, moves: self.game.moves().to_vec() });
                    self.review_job = None;
                    return;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.review_job = None;
                    return;
                }
            }
        }
    }

    /// The review, if it belongs to the current game.
    pub(super) fn current_review(&self) -> Option<&GameReview> {
        self.review.as_ref().filter(|r| r.moves == self.game.moves()).map(|r| &r.review)
    }

    pub(super) fn cancel_review(&mut self) {
        self.review_job = None;
    }

    /// Whether to show the review card: while reviewing, with a review, or when the game is over.
    pub(super) fn wants_review_card(&self) -> bool {
        self.review_job.is_some() || self.current_review().is_some() || (self.ending().is_some() && self.game.ply() > 0)
    }

    pub(super) fn review_card(&mut self, ui: &mut Ui) {
        let tr = self.settings.tr();
        let current = self.view_ply.unwrap_or(self.game.ply());
        let mut jump = None;
        let mut start = false;
        card(ui, |ui| {
            section_title(ui, tr.review_title());
            ui.add_space(4.0);
            if let Some(job) = &self.review_job {
                review_view::progress(ui, job.progress.0, job.progress.1, tr.review_progress());
            } else if let Some(review) = self.current_review() {
                jump = review_view::eval_graph(ui, review, current);
                ui.add_space(4.0);
                review_view::summary(ui, review, tr, MUTED);
            } else if ui.add(egui::Button::new(RichText::new(tr.review_game()).size(14.0)).min_size(egui::vec2(ui.available_width(), 30.0))).clicked() {
                start = true;
            }
        });
        if let Some(ply) = jump {
            self.view_ply = (ply < self.game.ply()).then_some(ply);
        }
        if start {
            self.start_review(ui.ctx());
        }
    }

    /// Arrows and label for the board while reviewing: on the position where a mistake was
    /// played, the move played (red) and the best one (green).
    pub(super) fn review_annotation(&self, ply: usize) -> (Vec<(Move, Color32)>, Option<String>) {
        let Some(review) = self.current_review() else { return (Vec::new(), None) };
        let tr = self.settings.tr();
        let san = |at: usize, m: Move| San::from_move(self.game.position_at(at), m).to_string();
        let annotated = |at: usize| {
            let r = &review.moves[at];
            let played = self.game.moves()[at];
            r.judgement.zip(r.best).map(|(j, best)| (format!("{}{}", san(at, played), j.symbol()), san(at, best), played, best))
        };
        if ply < review.moves.len() {
            if let Some((played_text, best_text, played, best)) = annotated(ply) {
                return (vec![(played, PLAYED_ARROW), (best, BEST_ARROW)], Some(tr.played_here(&played_text, &best_text)));
            }
        }
        if let Some((played_text, best_text, _, _)) = ply.checked_sub(1).and_then(annotated) {
            return (Vec::new(), Some(tr.best_was(&played_text, &best_text)));
        }
        (Vec::new(), None)
    }
}
