//! Game state: positions, moves and end-of-game detection.

use shakmaty::san::SanPlus;
use shakmaty::{Chess, Color, Move, Position};

use crate::engine::{GameContext, hash};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameStatus {
    Ongoing,
    Checkmate { winner: Color },
    Stalemate,
    InsufficientMaterial,
    FiftyMoves,
    Repetition,
}

impl GameStatus {
    pub fn is_over(self) -> bool {
        self != GameStatus::Ongoing
    }

    pub fn winner(self) -> Option<Color> {
        match self {
            GameStatus::Checkmate { winner } => Some(winner),
            _ => None,
        }
    }

}

/// English description, for logs and the command line. The interface translates the status itself.
impl std::fmt::Display for GameStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GameStatus::Ongoing => "in progress",
            GameStatus::Checkmate { winner: Color::White } => "checkmate, White wins",
            GameStatus::Checkmate { winner: Color::Black } => "checkmate, Black wins",
            GameStatus::Stalemate => "draw by stalemate",
            GameStatus::InsufficientMaterial => "draw by insufficient material",
            GameStatus::FiftyMoves => "draw by the 50-move rule",
            GameStatus::Repetition => "draw by threefold repetition",
        })
    }
}

#[derive(Clone)]
pub struct Game {
    /// `positions[0]` is the starting position; `positions[i]` is the position after `moves[i - 1]`.
    positions: Vec<Chess>,
    moves: Vec<Move>,
    sans: Vec<String>,
    hashes: Vec<u64>,
}

impl Default for Game {
    fn default() -> Self {
        Self::new(Chess::default())
    }
}

impl Game {
    pub fn new(start: Chess) -> Game {
        let h = hash(&start);
        Game { positions: vec![start], moves: Vec::new(), sans: Vec::new(), hashes: vec![h] }
    }

    pub fn start(&self) -> &Chess {
        &self.positions[0]
    }

    pub fn current(&self) -> &Chess {
        self.positions.last().expect("there is always a position")
    }

    /// Position after `ply` half-moves.
    pub fn position_at(&self, ply: usize) -> &Chess {
        &self.positions[ply.min(self.moves.len())]
    }

    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    pub fn sans(&self) -> &[String] {
        &self.sans
    }

    pub fn ply(&self) -> usize {
        self.moves.len()
    }

    pub fn last_move(&self) -> Option<Move> {
        self.moves.last().copied()
    }

    /// Plays a move if it is legal.
    pub fn play(&mut self, m: Move) -> bool {
        let pos = self.current();
        if !pos.is_legal(m) {
            return false;
        }
        let mut next = pos.clone();
        let san = SanPlus::from_move_and_play_unchecked(&mut next, m);
        self.hashes.push(hash(&next));
        self.positions.push(next);
        self.moves.push(m);
        self.sans.push(san.to_string());
        true
    }

    /// Takes back the last move.
    pub fn undo(&mut self) -> Option<Move> {
        let m = self.moves.pop()?;
        self.positions.pop();
        self.sans.pop();
        self.hashes.pop();
        Some(m)
    }

    pub fn status(&self) -> GameStatus {
        let pos = self.current();
        if pos.legal_moves().is_empty() {
            return if pos.is_check() {
                GameStatus::Checkmate { winner: !pos.turn() }
            } else {
                GameStatus::Stalemate
            };
        }
        if pos.is_insufficient_material() {
            return GameStatus::InsufficientMaterial;
        }
        if pos.halfmoves() >= 100 {
            return GameStatus::FiftyMoves;
        }
        let h = *self.hashes.last().expect("there is always a hash");
        if self.hashes.iter().filter(|&&x| x == h).count() >= 3 {
            return GameStatus::Repetition;
        }
        GameStatus::Ongoing
    }

    /// Context for an engine to think about the current position.
    pub fn context(&self) -> GameContext<'_> {
        GameContext {
            start: self.start(),
            moves: &self.moves,
            pos: self.current(),
            history: &self.hashes[..self.hashes.len() - 1],
        }
    }
}
