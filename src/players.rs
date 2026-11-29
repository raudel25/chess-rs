//! Jugadores simples: aleatorio y voraz.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use rand::Rng;
use rand::seq::IndexedRandom;
use shakmaty::{Move, Position};

use crate::engine::{Engine, GameContext, SearchInfo};
use crate::eval::evaluate_game;

/// Juega una jugada legal al azar.
pub struct RandomEngine;

impl Engine for RandomEngine {
    fn name(&self) -> &'static str {
        "Aleatorio"
    }

    fn choose(&mut self, ctx: &GameContext, _: Duration, _: &AtomicBool, _: &mut dyn FnMut(SearchInfo)) -> Option<Move> {
        ctx.pos.legal_moves().choose(&mut rand::rng()).copied()
    }
}

/// Elige la jugada con mejor evaluacion inmediata (profundidad 1).
pub struct GreedyEngine;

impl Engine for GreedyEngine {
    fn name(&self) -> &'static str {
        "Voraz"
    }

    fn choose(&mut self, ctx: &GameContext, _: Duration, _: &AtomicBool, _: &mut dyn FnMut(SearchInfo)) -> Option<Move> {
        let us = ctx.pos.turn();
        let mut rng = rand::rng();
        ctx.pos
            .legal_moves()
            .into_iter()
            .map(|m| {
                let mut child = ctx.pos.clone();
                child.play_unchecked(m);
                // el ruido rompe empates entre jugadas equivalentes
                (evaluate_game(&child, us) * 10 + rng.random_range(0..10), m)
            })
            .max_by_key(|(score, _)| *score)
            .map(|(_, m)| m)
    }
}
