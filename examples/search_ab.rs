//! Current MiniMax against a frozen copy of an earlier search (`search_ab/old_alphabeta.rs`, refreshed
//! when a search change is accepted; it now holds the search with LMR, history and PVS).
//! cargo run --release --example search_ab -- <games> <seconds> [level] [pesto]
//!
//! With `pesto`, the old search also uses the evaluation before the Texel tuning (to compare
//! with the whole earlier engine, as when recalibrating the levels).

#[path = "eval_ab/pesto.rs"]
#[allow(dead_code)]
mod pesto;
#[path = "search_ab/old_alphabeta.rs"]
#[allow(dead_code)]
mod old_alphabeta;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chess_rs::alphabeta::MiniMaxEngine;
use chess_rs::game::Game;
use chess_rs::{Engine, MAX_LEVEL};
use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use shakmaty::{Color, Position};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let games: usize = args.get(1).map_or(32, |a| a.parse().unwrap());
    let secs: f64 = args.get(2).map_or(0.5, |a| a.parse().unwrap());
    let level: u8 = args.get(3).map_or(MAX_LEVEL, |a| a.parse().unwrap());
    let old_pesto = args.get(4).is_some_and(|a| a == "pesto");
    let score = Arc::new(Mutex::new((0, 0, 0)));
    let next = Arc::new(AtomicUsize::new(0));
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let (score, next) = (score.clone(), next.clone());
            std::thread::spawn(move || loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= games {
                    break;
                }
                let new_is_white = i % 2 == 0;
                let mut new: Box<dyn Engine> = Box::new(MiniMaxEngine::new());
                let mut old: Box<dyn Engine> = if old_pesto {
                    Box::new(old_alphabeta::MiniMaxEngine::with_eval(pesto::evaluate_static))
                } else {
                    Box::new(old_alphabeta::MiniMaxEngine::new())
                };
                new.set_level(level);
                old.set_level(level);
                // each pair of games (one with each color) starts with the same 4 random moves
                let mut game = Game::default();
                let mut rng = StdRng::seed_from_u64((i / 2) as u64 + 2000);
                for _ in 0..4 {
                    let m = *game.current().legal_moves().choose(&mut rng).unwrap();
                    game.play(m);
                }
                let stop = AtomicBool::new(false);
                while !game.status().is_over() && game.ply() < 300 {
                    let white = game.current().turn() == Color::White;
                    let engine = if white == new_is_white { &mut new } else { &mut old };
                    let m = engine.choose(&game.context(), Duration::from_secs_f64(secs), &stop, &mut |_| {}).unwrap();
                    game.play(m);
                }
                let mut s = score.lock().unwrap();
                match game.status().winner() {
                    Some(c) if (c == Color::White) == new_is_white => s.0 += 1,
                    Some(_) => s.2 += 1,
                    None => s.1 += 1,
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    let (w, d, l) = *score.lock().unwrap();
    println!("level {level}: new search {w} - {l} old, draws {d} -> {:.0}%", (w as f64 + d as f64 / 2.0) / games as f64 * 100.0);
}
