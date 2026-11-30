//! Motores de ajedrez: MiniMax (alfa-beta), Monte Carlo Tree Search, voraz, aleatorio y Stockfish.

pub mod alphabeta;
pub mod engine;
pub mod eval;
pub mod game;
pub mod mcts;
pub mod pgn;
pub mod players;
pub mod stockfish;

pub use engine::{Engine, GameContext, MAX_LEVEL, Score, SearchInfo};

use std::fmt;

/// Tipos de jugador disponibles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PlayerKind {
    Human,
    Random,
    Greedy,
    MiniMax,
    Mcts,
    Stockfish,
}

impl PlayerKind {
    pub const ALL: [PlayerKind; 6] = [
        PlayerKind::Human,
        PlayerKind::Random,
        PlayerKind::Greedy,
        PlayerKind::MiniMax,
        PlayerKind::Mcts,
        PlayerKind::Stockfish,
    ];

    pub fn from_name(name: &str) -> Option<PlayerKind> {
        match name.to_ascii_lowercase().as_str() {
            "human" | "humano" => Some(PlayerKind::Human),
            "random" | "aleatorio" => Some(PlayerKind::Random),
            "greedy" | "voraz" => Some(PlayerKind::Greedy),
            "minimax" => Some(PlayerKind::MiniMax),
            "mcts" => Some(PlayerKind::Mcts),
            "stockfish" => Some(PlayerKind::Stockfish),
            _ => None,
        }
    }

    /// Crea el motor correspondiente con un nivel entre 1 y `MAX_LEVEL` (`None` para el humano).
    pub fn create_engine(self, level: u8) -> Result<Option<Box<dyn Engine>>, String> {
        let mut engine: Box<dyn Engine> = match self {
            PlayerKind::Human => return Ok(None),
            PlayerKind::Random => Box::new(players::RandomEngine),
            PlayerKind::Greedy => Box::new(players::GreedyEngine),
            PlayerKind::MiniMax => Box::new(alphabeta::MiniMaxEngine::new()),
            PlayerKind::Mcts => Box::new(mcts::MctsEngine::new()),
            PlayerKind::Stockfish => Box::new(stockfish::StockfishEngine::new(level)?),
        };
        engine.set_level(level);
        Ok(Some(engine))
    }

    /// Si el motor tiene niveles de juego.
    pub fn has_levels(self) -> bool {
        matches!(self, PlayerKind::MiniMax | PlayerKind::Mcts | PlayerKind::Stockfish)
    }

    /// Si el motor usa el tiempo por jugada (los simples responden al instante).
    pub fn uses_time(self) -> bool {
        matches!(self, PlayerKind::MiniMax | PlayerKind::Mcts | PlayerKind::Stockfish)
    }
}

impl fmt::Display for PlayerKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PlayerKind::Human => "Humano",
            PlayerKind::Random => "Aleatorio",
            PlayerKind::Greedy => "Voraz",
            PlayerKind::MiniMax => "MiniMax",
            PlayerKind::Mcts => "MCTS",
            PlayerKind::Stockfish => "Stockfish",
        })
    }
}
