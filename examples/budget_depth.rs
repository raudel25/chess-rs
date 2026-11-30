//! Average completed depth reached by MiniMax with each node budget (to calibrate the levels).
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use chess_rs::{alphabeta::MiniMaxEngine, game::Game, pgn::parse_fen, Engine};

fn main() {
    let fens = [
        "r1bq1rk1/pp2bppp/2n1pn2/3p4/2PP4/2N1PN2/PP1B1PPP/R2QKB1R w KQ - 0 8",
        "2rq1rk1/pb1nbppp/1p2pn2/2pp4/2PP4/1PN1PN2/PB2BPPP/2RQ1RK1 w - - 0 11",
        "r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4",
        "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        "r2q1rk1/pp1nbppp/2p1pn2/3p4/2PP4/2NBPN2/PPQ2PPP/R1B2RK1 b - - 0 9",
    ];
    for level in 1..=9u8 {
        let mut total = 0.0;
        for fen in fens {
            let game = Game::new(parse_fen(fen).unwrap());
            let mut engine = MiniMaxEngine::new();
            engine.set_level(level);
            let mut depth = 0;
            engine.choose(&game.context(), Duration::from_secs(5), &AtomicBool::new(false), &mut |i| depth = depth.max(i.depth.unwrap_or(0)));
            total += depth as f32;
        }
        println!("level {level}: average depth {:.1}", total / fens.len() as f32);
    }
}
