//! Live multi-line analysis of the position on the board.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;
use std::time::Duration;

use chess_rs::alphabeta::{AlphaBeta, Analysis};
use chess_rs::engine::hash;
use eframe::egui::{self, Color32, RichText, Ui};
use shakmaty::san::SanPlus;
use shakmaty::{Chess, Color, Move, Position};

use super::{ChessApp, MUTED, Mode, card, format_score, section_title};

/// Lines shown in the panel.
const LINES: usize = 3;
/// Analysis time per position (it also bounds the memory of the transposition table).
const MAX_TIME: Duration = Duration::from_secs(30);
/// Moves of each line shown in the panel.
const SHOWN_MOVES: usize = 8;
pub(super) const ANALYSIS_ARROW: Color32 = Color32::from_rgba_premultiplied(120, 70, 170, 170);

/// Identifies the analysed position: its hash and the number of moves before it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    hash: u64,
    ply: usize,
}

struct AnalysisJob {
    rx: Receiver<Analysis>,
    stop: Arc<AtomicBool>,
    key: Key,
}

impl Drop for AnalysisJob {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct LiveAnalysis {
    job: Option<AnalysisJob>,
    latest: Option<(Key, Analysis)>,
}

/// Line in SAN with move numbers, e.g. "12. Nf3 Nc6 13. d4".
fn line_text(pos: &Chess, moves: &[Move]) -> String {
    let mut pos = pos.clone();
    let mut parts = Vec::new();
    for (i, &m) in moves.iter().take(SHOWN_MOVES).enumerate() {
        let number = pos.fullmoves().get();
        if pos.turn() == Color::White {
            parts.push(format!("{number}."));
        } else if i == 0 {
            parts.push(format!("{number}..."));
        }
        parts.push(SanPlus::from_move_and_play_unchecked(&mut pos, m).to_string());
    }
    parts.join(" ")
}

impl ChessApp {
    fn analysis_wanted(&self) -> bool {
        // paused while an engine thinks (it would take CPU from it) and off in puzzles (it would
        // give the solution away)
        self.settings.show_analysis && self.mode == Mode::Play && self.job.is_none()
    }

    fn analysed_ply(&self) -> usize {
        self.view_ply.unwrap_or(self.game.ply())
    }

    fn analysis_key(&self) -> Key {
        let ply = self.analysed_ply();
        Key { hash: hash(self.game.position_at(ply)), ply }
    }

    /// Starts, restarts or stops the analysis thread and collects its results.
    pub(super) fn update_analysis(&mut self, ctx: &egui::Context) {
        if !self.analysis_wanted() {
            self.analysis.job = None;
            return;
        }
        let key = self.analysis_key();
        // a finished analysis keeps its job, so it is not repeated for the same position
        if self.analysis.job.as_ref().is_none_or(|j| j.key != key) {
            let ply = self.analysed_ply();
            let pos = self.game.position_at(ply).clone();
            let mut sub = self.game.clone();
            while sub.ply() > ply {
                sub.undo();
            }
            let history = sub.context().history.to_vec();
            let (tx, rx) = channel();
            let stop = Arc::new(AtomicBool::new(false));
            let (thread_stop, ctx) = (stop.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut search = AlphaBeta::new();
                search.analyze(&pos, &history, LINES, MAX_TIME, &thread_stop, &mut |analysis| {
                    let _ = tx.send(analysis.clone());
                    ctx.request_repaint();
                });
            });
            self.analysis.job = Some(AnalysisJob { rx, stop, key });
        }
        if let Some(job) = &self.analysis.job {
            if let Some(analysis) = job.rx.try_iter().last() {
                self.analysis.latest = Some((job.key, analysis));
            }
        }
    }

    fn current_analysis(&self) -> Option<&Analysis> {
        let key = self.analysis_key();
        self.analysis.latest.as_ref().filter(|(k, _)| *k == key).map(|(_, a)| a)
    }

    /// Best move of the live analysis, shown as an arrow.
    pub(super) fn analysis_arrow(&self) -> Option<Move> {
        if !self.settings.show_analysis || self.mode != Mode::Play {
            return None;
        }
        self.current_analysis()?.lines.first()?.moves.first().copied()
    }

    pub(super) fn analysis_card(&mut self, ui: &mut Ui) {
        if !self.settings.show_analysis || self.mode != Mode::Play {
            return;
        }
        let tr = self.settings.tr();
        let pos = self.game.position_at(self.analysed_ply()).clone();
        let analysis = self.current_analysis().cloned();
        let waiting = self.job.is_some();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, tr.analysis_title());
                if let Some(a) = &analysis {
                    ui.label(RichText::new(tr.analysis_depth(a.depth)).color(MUTED).size(12.0));
                }
            });
            match &analysis {
                _ if waiting => {
                    ui.label(RichText::new(tr.analysis_waiting()).color(MUTED).italics());
                }
                None => {
                    ui.label(RichText::new(tr.analysis_starting()).color(MUTED).italics());
                }
                Some(a) => {
                    for line in &a.lines {
                        let score = pos.turn().fold_wb(line.score, line.score.negate());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format_score(score)).monospace().strong().size(13.5));
                            ui.label(RichText::new(line_text(&pos, &line.moves)).monospace().size(12.5).color(MUTED));
                        });
                    }
                }
            }
        });
    }
}
