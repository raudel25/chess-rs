//! Post-game review: evaluates every position of a game and grades each move.
//!
//! Moves are graded by how much they lower the winning chances, as lichess does, so losing a few
//! pawns in a position that was already won or lost does not count as a mistake.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use shakmaty::{Color, Move, Position};

use crate::alphabeta::AlphaBeta;
use crate::engine::Score;
use crate::game::Game;

/// Centipawns treated as "decided" when converting mates and when averaging losses.
const DECIDED_CP: i32 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judgement {
    Inaccuracy,
    Mistake,
    Blunder,
}

impl Judgement {
    /// Annotation symbol used in move lists and PGN.
    pub fn symbol(self) -> &'static str {
        match self {
            Judgement::Inaccuracy => "?!",
            Judgement::Mistake => "?",
            Judgement::Blunder => "??",
        }
    }
}

/// Evaluation of a position from White's point of view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eval {
    Score(Score),
    /// The game is over in this position (checkmate or a draw).
    Final { winner: Option<Color> },
}

impl Eval {
    /// Approximate centipawns from White's point of view (mates and finished games become
    /// large values), for graphs and averages.
    pub fn white_cp(self) -> i32 {
        match self {
            Eval::Score(Score::Cp(cp)) => cp,
            Eval::Score(Score::Mate(n)) if n > 0 => 10 * DECIDED_CP - n,
            Eval::Score(Score::Mate(n)) => -10 * DECIDED_CP - n,
            Eval::Final { winner: Some(Color::White) } => 10 * DECIDED_CP,
            Eval::Final { winner: Some(Color::Black) } => -10 * DECIDED_CP,
            Eval::Final { winner: None } => 0,
        }
    }
}

/// Winning chances in [-1, 1] for a score in centipawns (lichess formula).
pub fn winning_chances(cp: i32) -> f32 {
    let cp = cp.clamp(-DECIDED_CP, DECIDED_CP) as f32;
    2.0 / (1.0 + (-0.003_682_08 * cp).exp()) - 1.0
}

/// Grade of a move from the mover's winning chances before (with the best move) and after it.
pub fn judge(chances_before: f32, chances_after: f32) -> Option<Judgement> {
    let drop = chances_before - chances_after;
    if drop >= 0.3 {
        Some(Judgement::Blunder)
    } else if drop >= 0.2 {
        Some(Judgement::Mistake)
    } else if drop >= 0.1 {
        Some(Judgement::Inaccuracy)
    } else {
        None
    }
}

/// Accuracy (0-100) of a move from the drop in win percentage, with the lichess formula.
fn move_accuracy(chances_before: f32, chances_after: f32) -> f32 {
    // win percentage in 0..100
    let (before, after) = (50.0 + 50.0 * chances_before, 50.0 + 50.0 * chances_after);
    (103.1668 * (-0.04354 * (before - after).max(0.0)).exp() - 3.1669).clamp(0.0, 100.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct MoveReview {
    /// Best move in the position where this move was played (`None` if it was the move played).
    pub best: Option<Move>,
    pub judgement: Option<Judgement>,
    /// Centipawns lost compared with the best move (capped), from the mover's point of view.
    pub cp_loss: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SideSummary {
    pub inaccuracies: u32,
    pub mistakes: u32,
    pub blunders: u32,
    /// Average centipawn loss.
    pub acpl: f32,
    /// Average move accuracy, 0-100.
    pub accuracy: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameReview {
    /// Evaluation of every position: `evals[i]` is the position after `i` half-moves.
    pub evals: Vec<Eval>,
    /// Review of every move: `moves[i]` is the move that leads to position `i + 1`.
    pub moves: Vec<MoveReview>,
    pub white: SideSummary,
    pub black: SideSummary,
}

impl GameReview {
    pub fn summary(&self, color: Color) -> &SideSummary {
        color.fold_wb(&self.white, &self.black)
    }
}

/// Reviews a game giving the engine `time_per_position` for each position. `progress` receives
/// (positions done, total). Returns `None` if `stop` interrupts it.
pub fn review_game(
    game: &Game,
    time_per_position: Duration,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(usize, usize),
) -> Option<GameReview> {
    let total = game.ply() + 1;
    let mut search = AlphaBeta::new();
    let mut evals = Vec::with_capacity(total);
    let mut best_moves = Vec::with_capacity(total);

    for ply in 0..total {
        let pos = game.position_at(ply);
        let (eval, best) = if pos.legal_moves().is_empty() || pos.is_insufficient_material() {
            let winner = pos.is_checkmate().then(|| !pos.turn());
            (Eval::Final { winner }, None)
        } else {
            let mut last = None;
            let mut sub = game.clone();
            while sub.ply() > ply {
                sub.undo();
            }
            let best = search.search(pos, sub.context().history, time_per_position, stop, &mut |info| last = info.score);
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            let score = last.unwrap_or(Score::Cp(0));
            (Eval::Score(pos.turn().fold_wb(score, score.negate())), best)
        };
        evals.push(eval);
        best_moves.push(best);
        progress(ply + 1, total);
    }

    let mut moves = Vec::with_capacity(game.ply());
    let mut sums = [(0i64, 0f32, 0u32), (0i64, 0f32, 0u32)];
    let mut summaries = [SideSummary::default(), SideSummary::default()];
    for (i, &played) in game.moves().iter().enumerate() {
        let mover = game.position_at(i).turn();
        let sign = mover.fold_wb(1, -1);
        let before = sign * evals[i].white_cp();
        let after = sign * evals[i + 1].white_cp();
        let best = best_moves[i].filter(|&b| b != played);
        // playing the best move costs nothing, whatever small noise the evaluations have
        let (judgement, cp_loss, accuracy) = if best.is_none() {
            (None, 0, 100.0)
        } else {
            let (wb, wa) = (winning_chances(before), winning_chances(after));
            let loss = (before.clamp(-DECIDED_CP, DECIDED_CP) - after.clamp(-DECIDED_CP, DECIDED_CP)).max(0);
            (judge(wb, wa), loss, move_accuracy(wb, wa))
        };
        let side = mover.fold_wb(0, 1);
        sums[side].0 += i64::from(cp_loss);
        sums[side].1 += accuracy;
        sums[side].2 += 1;
        match judgement {
            Some(Judgement::Inaccuracy) => summaries[side].inaccuracies += 1,
            Some(Judgement::Mistake) => summaries[side].mistakes += 1,
            Some(Judgement::Blunder) => summaries[side].blunders += 1,
            None => {}
        }
        moves.push(MoveReview { best, judgement, cp_loss });
    }
    for (summary, (loss, accuracy, count)) in summaries.iter_mut().zip(sums) {
        if count > 0 {
            summary.acpl = loss as f32 / count as f32;
            summary.accuracy = accuracy / count as f32;
        }
    }
    let [white, black] = summaries;
    Some(GameReview { evals, moves, white, black })
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::uci::UciMove;

    #[test]
    fn grading_follows_the_winning_chances() {
        // from equal to a lost queen: a blunder
        assert_eq!(judge(winning_chances(0), winning_chances(-900)), Some(Judgement::Blunder));
        // losing a pawn in an equal position: an inaccuracy
        assert_eq!(judge(winning_chances(0), winning_chances(-100)), Some(Judgement::Inaccuracy));
        // losing a pawn when completely winning: nothing
        assert_eq!(judge(winning_chances(1500), winning_chances(1400)), None);
        assert!(winning_chances(0).abs() < 1e-6 && winning_chances(5000) > 0.95);
        assert!((move_accuracy(0.2, 0.2) - 100.0).abs() < 0.01);
    }

    #[test]
    fn reviews_a_blunder() {
        // 1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6?? (allows 4. Qxf7#) 4. Qxf7#
        let mut game = Game::default();
        for uci in ["e2e4", "e7e5", "d1h5", "b8c6", "f1c4", "g8f6", "h5f7"] {
            let m = UciMove::from_ascii(uci.as_bytes()).unwrap().to_move(game.current()).unwrap();
            assert!(game.play(m));
        }
        let review = review_game(&game, Duration::from_millis(150), &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(review.evals.len(), 8);
        assert_eq!(review.evals[7], Eval::Final { winner: Some(Color::White) });
        // 3... Nf6 (index 5) is the blunder; the best move avoided the mate
        assert_eq!(review.moves[5].judgement, Some(Judgement::Blunder));
        assert!(review.moves[5].best.is_some());
        // 4. Qxf7# was the best move
        assert_eq!(review.moves[6].judgement, None);
        assert_eq!(review.black.blunders, 1);
        assert!(review.white.accuracy > review.black.accuracy);
    }
}
