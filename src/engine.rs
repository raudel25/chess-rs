//! Types shared by all engines.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use shakmaty::zobrist::{Zobrist64, ZobristHash};
use shakmaty::{Chess, EnPassantMode, Move};

use crate::eval::{MATE_SCORE, MATE_THRESHOLD};

/// Zobrist hash of a position.
#[inline]
pub fn hash(pos: &Chess) -> u64 {
    pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0
}

/// Game state handed to an engine.
pub struct GameContext<'a> {
    /// Starting position of the game.
    pub start: &'a Chess,
    /// Moves played since the starting position.
    pub moves: &'a [Move],
    /// Current position.
    pub pos: &'a Chess,
    /// Hashes of every position before the current one (to detect repetitions).
    pub history: &'a [u64],
}

/// Score from the point of view of the side to move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Score {
    /// Centipawns.
    Cp(i32),
    /// Mate in N moves (negative when we are getting mated).
    Mate(i32),
}

impl Score {
    /// Converts an internal search score.
    pub fn from_internal(score: i32) -> Score {
        if score >= MATE_THRESHOLD {
            Score::Mate((MATE_SCORE - score + 1) / 2)
        } else if score <= -MATE_THRESHOLD {
            Score::Mate(-(MATE_SCORE + score + 1) / 2)
        } else {
            Score::Cp(score)
        }
    }

    pub fn negate(self) -> Score {
        match self {
            Score::Cp(cp) => Score::Cp(-cp),
            Score::Mate(n) => Score::Mate(-n),
        }
    }
}

/// Progress information an engine reports while thinking.
#[derive(Clone, Debug, Default)]
pub struct SearchInfo {
    /// Completed depth (alpha-beta / Stockfish).
    pub depth: Option<u32>,
    /// Tree iterations (MCTS).
    pub iterations: Option<u64>,
    pub nodes: u64,
    pub score: Option<Score>,
    pub best: Option<Move>,
    pub elapsed: Duration,
}

pub trait Engine: Send {
    fn name(&self) -> &'static str;

    /// Picks a move. Must return before `limit` or as soon as `stop` is set.
    fn choose(
        &mut self,
        ctx: &GameContext,
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(SearchInfo),
    ) -> Option<Move>;

    /// Called when a new game starts or moves are taken back.
    fn reset(&mut self) {}

    /// Playing level between 1 and `MAX_LEVEL` (full strength). Engines without levels ignore it.
    fn set_level(&mut self, _level: u8) {}
}

/// Full-strength level.
pub const MAX_LEVEL: u8 = 10;

/// Default maximum thinking time per move with a clock: more time barely makes the engine stronger
/// against a person and the game becomes slow (with 60 minutes it used to take ~2 minutes per move).
pub const DEFAULT_MAX_MOVE_TIME: Duration = Duration::from_secs(5);

/// Time for one move when playing with a clock: spread as if ~40 moves were left, plus half the
/// increment, never more than `max` nor half of what is left.
pub fn allocate_time(remaining: Duration, increment: Duration, max: Duration) -> Duration {
    let planned = (remaining / 40 + increment / 2).min(max);
    let cap = (remaining / 2).saturating_sub(Duration::from_millis(30));
    planned.min(cap).max(Duration::from_millis(20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_time_spreads_the_clock() {
        let max = DEFAULT_MAX_MOVE_TIME;
        // 3 minutes without increment: 4.5 s
        assert_eq!(allocate_time(Duration::from_secs(180), Duration::ZERO, max), Duration::from_millis(4_500));
        // 1+2: 1.5 s + half the increment
        assert_eq!(allocate_time(Duration::from_secs(60), Duration::from_secs(2), max), Duration::from_millis(2_500));
        // with plenty of time, never more than the maximum
        assert_eq!(allocate_time(Duration::from_secs(3600), Duration::from_secs(10), max), max);
        assert_eq!(allocate_time(Duration::from_secs(3600), Duration::ZERO, Duration::from_secs(30)), Duration::from_secs(30));
        // when short on time, never spend more than half
        assert!(allocate_time(Duration::from_secs(1), Duration::from_secs(5), max) <= Duration::from_millis(470));
    }
}
