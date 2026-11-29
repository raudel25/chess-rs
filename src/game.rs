//! Estado de una partida: posiciones, jugadas y deteccion de fin.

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

    pub fn description(self) -> &'static str {
        match self {
            GameStatus::Ongoing => "En juego",
            GameStatus::Checkmate { winner: Color::White } => "Jaque mate: ganan las blancas",
            GameStatus::Checkmate { winner: Color::Black } => "Jaque mate: ganan las negras",
            GameStatus::Stalemate => "Tablas por ahogado",
            GameStatus::InsufficientMaterial => "Tablas por material insuficiente",
            GameStatus::FiftyMoves => "Tablas por la regla de 50 jugadas",
            GameStatus::Repetition => "Tablas por triple repeticion",
        }
    }
}

#[derive(Clone)]
pub struct Game {
    /// `positions[0]` es la posicion inicial; `positions[i]` es la posicion tras `moves[i - 1]`.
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
        self.positions.last().expect("siempre hay una posicion")
    }

    /// Posicion tras `ply` medias jugadas.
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

    /// Juega una jugada si es legal.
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

    /// Deshace la ultima jugada.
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
        let h = *self.hashes.last().expect("siempre hay un hash");
        if self.hashes.iter().filter(|&&x| x == h).count() >= 3 {
            return GameStatus::Repetition;
        }
        GameStatus::Ongoing
    }

    /// Contexto para que un motor piense sobre la posicion actual.
    pub fn context(&self) -> GameContext<'_> {
        GameContext {
            start: self.start(),
            moves: &self.moves,
            pos: self.current(),
            history: &self.hashes[..self.hashes.len() - 1],
        }
    }
}
