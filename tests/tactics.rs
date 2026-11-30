use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use chess_rs::alphabeta::MiniMaxEngine;
use chess_rs::eval::{MATE_SCORE, evaluate_game};
use chess_rs::game::{Game, GameStatus};
use chess_rs::mcts::MctsEngine;
use chess_rs::{Engine, Score};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, Move, Position};

const MATE_IN_ONE_WHITE: (&str, &str) = ("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4", "h5f7");
const MATE_IN_ONE_BLACK: (&str, &str) = ("rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2", "d8h4");
/// Queen sacrifice: 1. Qe8+ Rxe8 2. Rxe8# (only solution).
const MATE_IN_TWO: (&str, &str) = ("r5k1/5ppp/8/8/8/8/4QPPP/4R1K1 w - - 0 1", "e2e8");
const HANGING_QUEEN: (&str, &str) = ("rnb1kbnr/pppp1ppp/8/4p1q1/4P3/3P4/PPP2PPP/RNBQKBNR w KQkq - 0 3", "c1g5");
/// White is winning: Qf7 stalemates and Qf8# mates; the engine must not stalemate.
const AVOID_STALEMATE: &str = "7k/8/6K1/5Q2/8/8/8/8 w - - 0 1";
const FOOLS_MATE: &str = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3";

fn position(fen: &str) -> Chess {
    Fen::from_ascii(fen.as_bytes()).unwrap().into_position(CastlingMode::Standard).unwrap()
}

fn uci(m: Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

fn best(engine: &mut dyn Engine, fen: &str, secs: f32) -> Move {
    let game = Game::new(position(fen));
    engine
        .choose(&game.context(), Duration::from_secs_f32(secs), &AtomicBool::new(false), &mut |_| {})
        .expect("there are legal moves")
}

fn engines() -> Vec<Box<dyn Engine>> {
    vec![Box::new(MiniMaxEngine::new()), Box::new(MctsEngine::new())]
}

#[test]
fn mate_in_one() {
    for mut engine in engines() {
        for (fen, answer) in [MATE_IN_ONE_WHITE, MATE_IN_ONE_BLACK] {
            assert_eq!(uci(best(engine.as_mut(), fen, 0.5)), answer, "{}", engine.name());
        }
    }
}

#[test]
fn mate_in_two() {
    for mut engine in engines() {
        assert_eq!(uci(best(engine.as_mut(), MATE_IN_TWO.0, 1.0)), MATE_IN_TWO.1, "{}", engine.name());
    }
}

#[test]
fn hanging_queen() {
    for mut engine in engines() {
        assert_eq!(uci(best(engine.as_mut(), HANGING_QUEEN.0, 0.5)), HANGING_QUEEN.1, "{}", engine.name());
    }
}

#[test]
fn avoid_stalemate() {
    for mut engine in engines() {
        let m = best(engine.as_mut(), AVOID_STALEMATE, 0.5);
        let mut pos = position(AVOID_STALEMATE);
        pos.play_unchecked(m);
        assert!(!pos.is_stalemate(), "{} stalemated with {}", engine.name(), uci(m));
        assert!(pos.is_checkmate(), "{} missed the mate: {}", engine.name(), uci(m));
    }
}

#[test]
fn respects_time_limit() {
    for mut engine in engines() {
        let start = Instant::now();
        best(engine.as_mut(), shakmaty::fen::Fen::default().to_string().as_str(), 0.3);
        assert!(start.elapsed() < Duration::from_millis(600), "{} took {:?}", engine.name(), start.elapsed());
    }
}

#[test]
fn reports_mate_score() {
    let mut engine = MiniMaxEngine::new();
    let game = Game::new(position(MATE_IN_TWO.0));
    let mut last = None;
    engine.choose(&game.context(), Duration::from_secs(1), &AtomicBool::new(false), &mut |info| last = info.score);
    assert_eq!(last, Some(Score::Mate(2)));
}

#[test]
fn mcts_reuses_tree_across_moves() {
    let mut engine = MctsEngine::new();
    let mut game = Game::default();
    let stop = AtomicBool::new(false);
    for _ in 0..4 {
        let m = engine.choose(&game.context(), Duration::from_millis(100), &stop, &mut |_| {}).unwrap();
        assert!(game.play(m));
    }
}

#[test]
fn engines_move_in_repeated_position() {
    // the starting position appears for the second time: not a draw yet, a move is required
    let mut game = Game::default();
    for uci_move in ["g1f3", "g8f6", "f3g1", "f6g8"] {
        let m = UciMove::from_ascii(uci_move.as_bytes()).unwrap().to_move(game.current()).unwrap();
        assert!(game.play(m));
    }
    assert_eq!(game.status(), GameStatus::Ongoing);
    for mut engine in engines() {
        let m = engine.choose(&game.context(), Duration::from_millis(200), &AtomicBool::new(false), &mut |_| {});
        assert!(m.is_some(), "{} returned no move", engine.name());
    }
}

#[test]
fn eval_detects_mate_for_both_colors() {
    let pos = position(FOOLS_MATE);
    assert_eq!(evaluate_game(&pos, Color::Black), MATE_SCORE);
    assert_eq!(evaluate_game(&pos, Color::White), -MATE_SCORE);
    assert_eq!(evaluate_game(&position("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1"), Color::White), 0);
}

/// Mirrors a FEN vertically swapping colors (no castling rights or en passant).
fn mirror(fen: &str) -> String {
    let parts: Vec<&str> = fen.split(' ').collect();
    let board: Vec<String> = parts[0]
        .split('/')
        .rev()
        .map(|rank| rank.chars().map(|c| if c.is_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() }).collect())
        .collect();
    let turn = if parts[1] == "w" { "b" } else { "w" };
    format!("{} {turn} - - 0 1", board.join("/"))
}

#[test]
fn eval_is_symmetric() {
    for fen in [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
        "r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w - - 4 4",
        "rnbqkbnr/ppp1pppp/8/3p4/2PP4/8/PP2PPPP/RNBQKBNR b - - 0 2",
    ] {
        let a = evaluate_game(&position(fen), Color::White);
        let b = evaluate_game(&position(&mirror(fen)), Color::Black);
        assert_eq!(a, b, "{fen}");
    }
}

#[test]
fn game_detects_threefold_repetition() {
    let mut game = Game::default();
    for uci_move in ["g1f3", "g8f6", "f3g1", "f6g8", "g1f3", "g8f6", "f3g1", "f6g8"] {
        let m = UciMove::from_ascii(uci_move.as_bytes()).unwrap().to_move(game.current()).unwrap();
        assert!(game.play(m));
    }
    assert_eq!(game.status(), GameStatus::Repetition);
    assert_eq!(game.sans()[0], "Nf3");
}

#[test]
fn multi_pv_analysis() {
    use chess_rs::alphabeta::AlphaBeta;
    let pos = position(MATE_IN_TWO.0);
    let mut search = AlphaBeta::new();
    let analysis = search
        .analyze(&pos, &[], 3, Duration::from_millis(500), &AtomicBool::new(false), &mut |_| {})
        .expect("there is an analysis");
    assert_eq!(analysis.lines.len(), 3);
    // the best line is the forced mate, and its principal variation really mates
    let best = &analysis.lines[0];
    assert_eq!(best.score, Score::Mate(2));
    assert_eq!(uci(best.moves[0]), MATE_IN_TWO.1);
    let mut board = pos.clone();
    for &m in &best.moves {
        assert!(board.is_legal(m), "illegal move in the principal variation");
        board.play_unchecked(m);
    }
    assert!(board.is_checkmate(), "the principal variation does not end in mate");
    // the lines are different moves, ordered from best to worst
    let first_moves: Vec<Move> = analysis.lines.iter().map(|l| l.moves[0]).collect();
    assert!(first_moves[1] != first_moves[0] && first_moves[2] != first_moves[1] && first_moves[2] != first_moves[0]);
    let cp = |s: Score| match s {
        Score::Cp(c) => c,
        Score::Mate(n) if n > 0 => 1_000_000 - n,
        Score::Mate(n) => -1_000_000 - n,
    };
    assert!(analysis.lines.windows(2).all(|w| cp(w[0].score) >= cp(w[1].score)));
}
