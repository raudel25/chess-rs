use std::sync::atomic::AtomicBool;
use std::time::Duration;
use chess_rs::{Engine, game::Game, alphabeta::MiniMaxEngine, mcts::MctsEngine};
use shakmaty::{fen::Fen, CastlingMode, Chess};

fn main() {
    let pos: Chess = Fen::from_ascii(b"r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4").unwrap().into_position(CastlingMode::Standard).unwrap();
    let game = Game::new(pos);
    let stop = AtomicBool::new(false);
    for (name, mut e) in [("minimax", Box::new(MiniMaxEngine::new()) as Box<dyn Engine>), ("mcts", Box::new(MctsEngine::new()))] {
        let mut last = None;
        e.choose(&game.context(), Duration::from_secs(1), &stop, &mut |i| last = Some(i));
        let i = last.unwrap();
        println!("{name}: depth {:?} iters {:?} nodes {} score {:?} in {:?}", i.depth, i.iterations, i.nodes, i.score, i.elapsed);
    }
}
