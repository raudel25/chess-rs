//! API of the chess library for the Flutter app.
//!
//! Squares are numbered 0..64 from a1 (0) to h8 (63). Moves travel as UCI strings; castling is
//! written king-to-destination (`e1g1`), and `to` in [`LegalMove`] is always the king's final square.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, anyhow};
use chess_rs::game::{Game, GameStatus};
use chess_rs::{Engine, PlayerKind};
use flutter_rust_bridge::frb;
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Move, Position, Role, Square};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceRole {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl From<Role> for PieceRole {
    fn from(role: Role) -> Self {
        match role {
            Role::Pawn => PieceRole::Pawn,
            Role::Knight => PieceRole::Knight,
            Role::Bishop => PieceRole::Bishop,
            Role::Rook => PieceRole::Rook,
            Role::Queen => PieceRole::Queen,
            Role::King => PieceRole::King,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BoardPiece {
    pub square: u8,
    pub white: bool,
    pub role: PieceRole,
}

#[derive(Clone, Debug)]
pub struct LegalMove {
    pub from: u8,
    /// Final square of the moving piece (the king's, when castling).
    pub to: u8,
    pub promotion: Option<PieceRole>,
    pub uci: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ongoing,
    WhiteWins,
    BlackWins,
    Stalemate,
    InsufficientMaterial,
    FiftyMoves,
    Repetition,
}

impl From<GameStatus> for Outcome {
    fn from(status: GameStatus) -> Self {
        match status {
            GameStatus::Ongoing => Outcome::Ongoing,
            GameStatus::Checkmate { winner: Color::White } => Outcome::WhiteWins,
            GameStatus::Checkmate { winner: Color::Black } => Outcome::BlackWins,
            GameStatus::Stalemate => Outcome::Stalemate,
            GameStatus::InsufficientMaterial => Outcome::InsufficientMaterial,
            GameStatus::FiftyMoves => Outcome::FiftyMoves,
            GameStatus::Repetition => Outcome::Repetition,
        }
    }
}

/// Final square of the moving piece: the king's when castling (`Move::to()` is the rook's).
fn destination(m: Move) -> Square {
    match m.castling_side() {
        Some(side) => Square::from_coords(side.king_to_file(), m.to().rank()),
        None => m.to(),
    }
}

fn uci(m: Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

/// A game: starting position plus the moves played.
#[frb(opaque)]
pub struct ChessGame {
    game: Game,
}

impl ChessGame {
    #[frb(sync)]
    pub fn new() -> ChessGame {
        ChessGame { game: Game::default() }
    }

    #[frb(sync)]
    pub fn from_fen(fen: String) -> anyhow::Result<ChessGame> {
        let fen: Fen = fen.trim().parse().context("invalid FEN")?;
        let pos: Chess = fen.into_position(CastlingMode::Standard).context("illegal position")?;
        Ok(ChessGame { game: Game::new(pos) })
    }

    /// Independent copy, to hand to an engine while the game goes on.
    #[frb(sync)]
    pub fn copy(&self) -> ChessGame {
        ChessGame { game: self.game.clone() }
    }

    #[frb(sync)]
    pub fn fen(&self) -> String {
        Fen::from_position(self.game.current(), EnPassantMode::Legal).to_string()
    }

    #[frb(sync)]
    pub fn pieces(&self) -> Vec<BoardPiece> {
        self.game
            .current()
            .board()
            .iter()
            .map(|(sq, piece)| BoardPiece { square: sq as u8, white: piece.color.is_white(), role: piece.role.into() })
            .collect()
    }

    #[frb(sync)]
    pub fn white_to_move(&self) -> bool {
        self.game.current().turn().is_white()
    }

    /// Square of the king in check, if any.
    #[frb(sync)]
    pub fn checked_king(&self) -> Option<u8> {
        let pos = self.game.current();
        if pos.is_check() { pos.board().king_of(pos.turn()).map(|sq| sq as u8) } else { None }
    }

    #[frb(sync)]
    pub fn legal_moves(&self) -> Vec<LegalMove> {
        self.game
            .current()
            .legal_moves()
            .into_iter()
            .map(|m| LegalMove {
                from: m.from().map_or(0, |sq| sq as u8),
                to: destination(m) as u8,
                promotion: m.promotion().map(PieceRole::from),
                uci: uci(m),
            })
            .collect()
    }

    /// Plays a move in UCI notation. Fails if it is not legal.
    #[frb(sync)]
    pub fn play(&mut self, uci: String) -> anyhow::Result<()> {
        let m = uci
            .parse::<UciMove>()
            .ok()
            .and_then(|u| u.to_move(self.game.current()).ok())
            .ok_or_else(|| anyhow!("illegal move {uci}"))?;
        if self.game.play(m) { Ok(()) } else { Err(anyhow!("illegal move {uci}")) }
    }

    /// Takes back the last move and returns it in UCI notation.
    #[frb(sync)]
    pub fn undo(&mut self) -> Option<String> {
        self.game.undo().map(uci)
    }

    /// Last move as (origin, destination), to highlight it.
    #[frb(sync)]
    pub fn last_move(&self) -> Option<Vec<u8>> {
        let m = self.game.last_move()?;
        Some(vec![m.from()? as u8, destination(m) as u8])
    }

    #[frb(sync)]
    pub fn ply(&self) -> u32 {
        self.game.ply() as u32
    }

    #[frb(sync)]
    pub fn sans(&self) -> Vec<String> {
        self.game.sans().to_vec()
    }

    #[frb(sync)]
    pub fn outcome(&self) -> Outcome {
        self.game.status().into()
    }
}

/// Engines available on mobile (Stockfish needs an external process).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    Random,
    Greedy,
    MiniMax,
    Mcts,
}

impl From<EngineKind> for PlayerKind {
    fn from(kind: EngineKind) -> Self {
        match kind {
            EngineKind::Random => PlayerKind::Random,
            EngineKind::Greedy => PlayerKind::Greedy,
            EngineKind::MiniMax => PlayerKind::MiniMax,
            EngineKind::Mcts => PlayerKind::Mcts,
        }
    }
}

#[frb(sync)]
pub fn max_level() -> u8 {
    chess_rs::MAX_LEVEL
}

/// An engine. `choose` runs on a worker thread; `stop` can be called meanwhile.
#[frb(opaque)]
pub struct ChessEngine {
    engine: Mutex<Box<dyn Engine>>,
    stop: Arc<AtomicBool>,
}

impl ChessEngine {
    #[frb(sync)]
    pub fn new(kind: EngineKind, level: u8) -> ChessEngine {
        let engine = PlayerKind::from(kind)
            .create_engine(level.clamp(1, chess_rs::MAX_LEVEL))
            .expect("only Stockfish can fail to start")
            .expect("engine kinds are never human");
        ChessEngine { engine: Mutex::new(engine), stop: Arc::new(AtomicBool::new(false)) }
    }

    /// Best move (UCI) for the game's current position, thinking at most `millis`.
    pub fn choose(&self, game: ChessGame, millis: u32) -> Option<String> {
        let mut engine = self.engine.lock().expect("engine mutex poisoned");
        self.stop.store(false, Ordering::Relaxed);
        let limit = Duration::from_millis(millis.into());
        engine.choose(&game.game.context(), limit, &self.stop, &mut |_| {}).map(uci)
    }

    /// Asks a running `choose` to return as soon as possible.
    #[frb(sync)]
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Forgets what the engine learned (new game or moves taken back).
    pub fn reset(&self) {
        self.engine.lock().expect("engine mutex poisoned").reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn castling_is_king_to_destination() {
        let game = ChessGame::from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1".into()).unwrap();
        let castles: Vec<_> = game.legal_moves().into_iter().filter(|m| m.from == 4 && (m.to == 6 || m.to == 2)).collect();
        assert_eq!(castles.len(), 2);
        assert!(castles.iter().any(|m| m.uci == "e1g1"));
        let mut game = game;
        game.play("e1g1".into()).unwrap();
        assert_eq!(game.last_move(), Some(vec![4, 6]));
        assert_eq!(game.sans(), vec!["O-O"]);
    }

    #[test]
    fn promotions_and_undo() {
        let mut game = ChessGame::from_fen("8/P7/8/8/8/8/k7/4K3 w - - 0 1".into()).unwrap();
        assert_eq!(game.legal_moves().iter().filter(|m| m.from == 48 && m.to == 56).count(), 4);
        game.play("a7a8q".into()).unwrap();
        assert_eq!(game.undo().as_deref(), Some("a7a8q"));
        assert!(game.play("a7b8q".into()).is_err());
    }

    #[test]
    fn engines_play_a_game() {
        let mut game = ChessGame::new();
        let white = ChessEngine::new(EngineKind::MiniMax, 3);
        let black = ChessEngine::new(EngineKind::Mcts, 3);
        while game.outcome() == Outcome::Ongoing && game.ply() < 40 {
            let engine = if game.white_to_move() { &white } else { &black };
            let uci = engine.choose(game.copy(), 50).expect("a move in an ongoing game");
            game.play(uci).unwrap();
        }
        assert_eq!(game.sans().len() as u32, game.ply());
    }
}
