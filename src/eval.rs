//! Static evaluation: a sum of terms (material and square of every piece, pawn structure, bishop
//! pair, rooks on open files, mobility, king safety and tempo), each with a middlegame and an
//! endgame weight that are mixed by the game phase.
//!
//! The weights are in `eval_params.rs`, fitted with Texel's method (`examples/texel_tune.rs`) on
//! positions from self-play games (`examples/texel_data.rs`). The starting point were the PeSTO
//! tables and values (Ronald Friederich, based on Rofchade):
//! https://www.chessprogramming.org/PeSTO%27s_Evaluation_Function
//!
//! The terms are computed once, in `terms`, for any [`Sink`]: the evaluation adds up the weights,
//! and [`trace`] records how many times each term appears, which is what the tuner needs.

use std::sync::LazyLock;

use shakmaty::{Bitboard, Board, Chess, Color, File, Position, Role, Square, attacks};

use crate::eval_params::PARAMS;

pub const MATE_SCORE: i32 = 100_000;
pub const INF: i32 = 1_000_000;

/// A mate `ply` moves away or closer is recognised by being close to `MATE_SCORE`.
pub const MATE_THRESHOLD: i32 = MATE_SCORE - 1_000;

/// Rough value of each piece, used to order moves and prune in the search.
pub const fn piece_value(role: Role) -> i32 {
    match role {
        Role::Pawn => 100,
        Role::Knight => 320,
        Role::Bishop => 330,
        Role::Rook => 500,
        Role::Queen => 900,
        Role::King => 20_000,
    }
}

// Layout of the parameters: the index of every term in `PARAMS`.
/// Material plus square of each piece: `PSQT + 64 * piece + square`, the square seen from the
/// piece's own side (a1 = 0, so a black pawn on e7 uses e2).
pub const PSQT: usize = 0;
pub const DOUBLED_PAWN: usize = PSQT + 6 * 64;
pub const ISOLATED_PAWN: usize = DOUBLED_PAWN + 1;
/// Passed pawn, by rank from its own side (8 entries; a pawn is never on the first or last one).
pub const PASSED_PAWN: usize = ISOLATED_PAWN + 1;
pub const BISHOP_PAIR: usize = PASSED_PAWN + 8;
pub const ROOK_OPEN_FILE: usize = BISHOP_PAIR + 1;
pub const ROOK_SEMI_OPEN_FILE: usize = ROOK_OPEN_FILE + 1;
/// Squares a knight, bishop, rook or queen (4 entries) can move to: empty or enemy, and not
/// attacked by an enemy pawn.
pub const MOBILITY: usize = ROOK_SEMI_OPEN_FILE + 1;
/// Squares around the enemy king (and its own) attacked by a knight, bishop, rook or queen.
pub const KING_ATTACK: usize = MOBILITY + 4;
/// Own pawns in front of the king: its file and the adjacent ones, one or two ranks ahead.
pub const PAWN_SHIELD: usize = KING_ATTACK + 4;
/// King on a file without own pawns.
pub const KING_OPEN_FILE: usize = PAWN_SHIELD + 1;
/// Bonus for the side to move.
pub const TEMPO: usize = KING_OPEN_FILE + 1;
pub const PARAM_COUNT: usize = TEMPO + 1;

/// The current weights (the starting point of the tuner).
pub fn params() -> &'static [(i32, i32); PARAM_COUNT] {
    &PARAMS
}

/// Weight of each piece in the game phase: 24 with all pieces on the board, 0 with none.
const PHASE_WEIGHT: [i32; 6] = [0, 1, 1, 2, 4, 0];
pub const MAX_PHASE: i32 = 24;
const ROLES: [Role; 6] = [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen, Role::King];

const fn role_index(role: Role) -> usize {
    match role {
        Role::Pawn => 0,
        Role::Knight => 1,
        Role::Bishop => 2,
        Role::Rook => 3,
        Role::Queen => 4,
        Role::King => 5,
    }
}

/// Receives the terms of a position: `count` times the term `term` for `color`.
pub trait Sink {
    fn add(&mut self, color: Color, term: usize, count: i32);
}

/// Adds up the weights, White minus Black.
#[derive(Default)]
struct Weights {
    mg: i32,
    eg: i32,
}

impl Sink for Weights {
    #[inline]
    fn add(&mut self, color: Color, term: usize, count: i32) {
        let (mg, eg) = PARAMS[term];
        let count = color.fold_wb(count, -count);
        self.mg += mg * count;
        self.eg += eg * count;
    }
}

/// How many times each term appears in a position (White's minus Black's), and its phase.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    /// Terms that do not cancel out, as (term, count).
    pub terms: Vec<(u16, i16)>,
    pub phase: i32,
}

impl Trace {
    /// Evaluation from White's point of view with the given weights (what `evaluate_static`
    /// computes with `PARAMS`).
    pub fn evaluate(&self, params: &[(i32, i32)]) -> i32 {
        let (mut mg, mut eg) = (0, 0);
        for &(term, count) in &self.terms {
            mg += params[term as usize].0 * i32::from(count);
            eg += params[term as usize].1 * i32::from(count);
        }
        mix(mg, eg, self.phase)
    }
}

struct Counts([i32; PARAM_COUNT]);

impl Sink for Counts {
    fn add(&mut self, color: Color, term: usize, count: i32) {
        self.0[term] += color.fold_wb(count, -count);
    }
}

/// The terms of a position, for tuning the weights.
pub fn trace(pos: &Chess) -> Trace {
    let mut counts = Counts([0; PARAM_COUNT]);
    terms(pos.board(), pos.turn(), &mut counts);
    let terms = counts.0.iter().enumerate().filter(|(_, n)| **n != 0).map(|(term, &n)| (term as u16, n as i16)).collect();
    Trace { terms, phase: game_phase(pos.board()) }
}

/// Precomputed masks, by [color][square] (a1 = 0).
struct Masks {
    /// Squares ahead of a pawn on its file and the adjacent ones: with no enemy pawns there, it is passed.
    passed: [[Bitboard; 64]; 2],
    /// Pawn shield squares of a king.
    shield: [[Bitboard; 64]; 2],
    adjacent_files: [Bitboard; 8],
}

fn color_index(color: Color) -> usize {
    color.fold_wb(0, 1)
}

static MASKS: LazyLock<Masks> = LazyLock::new(|| {
    let mut passed = [[Bitboard::EMPTY; 64]; 2];
    let mut shield = [[Bitboard::EMPTY; 64]; 2];
    let mut adjacent_files = [Bitboard::EMPTY; 8];

    for f in 0..8u32 {
        for g in [f.wrapping_sub(1), f + 1] {
            if g < 8 {
                adjacent_files[f as usize] |= Bitboard::from_file(File::new(g));
            }
        }
    }
    for color in Color::ALL {
        let c = color_index(color);
        for sq in Square::ALL {
            let (file, rank) = (sq.file().to_u32(), sq.rank().to_u32());
            // ranks ahead of `rank` from `color`'s side
            let ahead = |other: Square| -> Option<u32> {
                let r = other.rank().to_u32();
                if color.is_white() { r.checked_sub(rank).filter(|&d| d > 0) } else { rank.checked_sub(r).filter(|&d| d > 0) }
            };
            for other in Square::ALL {
                let near_file = other.file().to_u32().abs_diff(file) <= 1;
                if near_file && ahead(other).is_some() {
                    passed[c][sq.to_usize()].add(other);
                }
                if near_file && ahead(other).is_some_and(|d| d <= 2) {
                    shield[c][sq.to_usize()].add(other);
                }
            }
        }
    }
    Masks { passed, shield, adjacent_files }
});

/// Square seen from `color`'s side (a black piece on e7 is on e2 for it).
fn relative(color: Color, sq: Square) -> usize {
    color.fold_wb(sq.to_usize(), sq.to_usize() ^ 56)
}

/// Every term of the position, for both colors.
fn terms(board: &Board, turn: Color, sink: &mut impl Sink) {
    for color in Color::ALL {
        side_terms(board, color, sink);
    }
    sink.add(turn, TEMPO, 1);
}

/// Terms of one side.
fn side_terms(board: &Board, color: Color, sink: &mut impl Sink) {
    let masks = &*MASKS;
    let c = color_index(color);
    let ours = board.by_color(color);
    let theirs = board.by_color(!color);
    let occupied = board.occupied();

    for role in ROLES {
        for sq in board.by_role(role) & ours {
            sink.add(color, PSQT + 64 * role_index(role) + relative(color, sq), 1);
        }
    }

    // pawn structure
    let our_pawns = board.pawns() & ours;
    let their_pawns = board.pawns() & theirs;
    for f in 0..8u32 {
        let on_file = (our_pawns & Bitboard::from_file(File::new(f))).count() as i32;
        if on_file > 1 {
            sink.add(color, DOUBLED_PAWN, on_file - 1);
        }
        if on_file > 0 && (our_pawns & masks.adjacent_files[f as usize]).is_empty() {
            sink.add(color, ISOLATED_PAWN, on_file);
        }
    }
    for sq in our_pawns {
        if (their_pawns & masks.passed[c][sq.to_usize()]).is_empty() {
            sink.add(color, PASSED_PAWN + relative(color, sq) / 8, 1);
        }
    }

    if (board.bishops() & ours).count() >= 2 {
        sink.add(color, BISHOP_PAIR, 1);
    }
    for sq in board.rooks() & ours {
        let file = Bitboard::from_file(sq.file());
        if (board.pawns() & file).is_empty() {
            sink.add(color, ROOK_OPEN_FILE, 1);
        } else if (our_pawns & file).is_empty() {
            sink.add(color, ROOK_SEMI_OPEN_FILE, 1);
        }
    }

    // mobility and attacks on the squares around the enemy king
    let mut pawn_attacked = Bitboard::EMPTY;
    for sq in their_pawns {
        pawn_attacked |= attacks::pawn_attacks(!color, sq);
    }
    let area = !ours & !pawn_attacked;
    let king_zone = board.king_of(!color).map_or(Bitboard::EMPTY, |k| attacks::king_attacks(k).with(k));
    for (i, role) in [Role::Knight, Role::Bishop, Role::Rook, Role::Queen].into_iter().enumerate() {
        for sq in board.by_role(role) & ours {
            let reach = match role {
                Role::Knight => attacks::knight_attacks(sq),
                Role::Bishop => attacks::bishop_attacks(sq, occupied),
                Role::Rook => attacks::rook_attacks(sq, occupied),
                _ => attacks::queen_attacks(sq, occupied),
            };
            sink.add(color, MOBILITY + i, (reach & area).count() as i32);
            sink.add(color, KING_ATTACK + i, (reach & king_zone).count() as i32);
        }
    }

    // own king safety
    if let Some(king) = board.king_of(color) {
        sink.add(color, PAWN_SHIELD, (our_pawns & masks.shield[c][king.to_usize()]).count() as i32);
        if (our_pawns & Bitboard::from_file(king.file())).is_empty() {
            sink.add(color, KING_OPEN_FILE, 1);
        }
    }
}

/// Game phase: `MAX_PHASE` with all pieces, 0 in a king-and-pawn ending.
pub fn game_phase(board: &Board) -> i32 {
    let phase: i32 = ROLES.iter().map(|&role| board.by_role(role).count() as i32 * PHASE_WEIGHT[role_index(role)]).sum();
    phase.min(MAX_PHASE)
}

/// Mixes the middlegame and endgame scores by the phase.
fn mix(mg: i32, eg: i32, phase: i32) -> i32 {
    (mg * phase + eg * (MAX_PHASE - phase)) / MAX_PHASE
}

/// Evaluation from White's point of view, with `turn` to move.
fn white_score(board: &Board, turn: Color) -> i32 {
    let mut weights = Weights::default();
    terms(board, turn, &mut weights);
    mix(weights.mg, weights.eg, game_phase(board))
}

/// Static evaluation from the side to move's point of view (does not detect the end of the game).
#[inline]
pub fn evaluate_static(pos: &Chess) -> i32 {
    let score = white_score(pos.board(), pos.turn());
    pos.turn().fold_wb(score, -score)
}

/// Full evaluation from `color`'s point of view, detecting mate and draws.
pub fn evaluate_game(pos: &Chess, color: Color) -> i32 {
    if pos.is_checkmate() {
        return if pos.turn() == color { -MATE_SCORE } else { MATE_SCORE };
    }
    if pos.is_stalemate() || pos.is_insufficient_material() {
        return 0;
    }
    let score = white_score(pos.board(), pos.turn());
    color.fold_wb(score, -score)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::CastlingMode;
    use shakmaty::fen::Fen;

    fn position(fen: &str) -> Chess {
        Fen::from_ascii(fen.as_bytes()).unwrap().into_position(CastlingMode::Standard).unwrap()
    }

    /// Count of a term in the trace (White's minus Black's).
    fn count(fen: &str, term: usize) -> i16 {
        trace(&position(fen)).terms.iter().find(|(t, _)| *t as usize == term).map_or(0, |&(_, n)| n)
    }

    #[test]
    fn starting_position_only_has_the_tempo() {
        let t = trace(&position("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"));
        assert_eq!(t.terms, vec![(TEMPO as u16, 1)]);
    }

    #[test]
    fn the_trace_gives_the_same_evaluation() {
        // varied positions: the bundled puzzles
        for line in crate::puzzle::BUNDLED.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
            let pos = position(line.split(';').next().unwrap());
            let white = trace(&pos).evaluate(&PARAMS);
            assert_eq!(evaluate_static(&pos), pos.turn().fold_wb(white, -white), "{line}");
        }
    }

    #[test]
    fn phase_goes_from_middlegame_to_endgame() {
        assert_eq!(game_phase(position("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").board()), MAX_PHASE);
        assert_eq!(game_phase(position("4k3/pppp4/8/8/8/8/4PPPP/4K3 w - - 0 1").board()), 0);
    }

    #[test]
    fn passed_pawns() {
        // the white pawn on d5 is passed unless the black one is on c6
        assert_eq!(count("4k3/8/p7/3P4/8/8/8/4K3 w - - 0 1", PASSED_PAWN + 4), 1);
        assert_eq!(count("4k3/8/2p5/3P4/8/8/8/4K3 w - - 0 1", PASSED_PAWN + 4), 0);
        // a black pawn on d4 is on its fifth rank
        assert_eq!(count("4k3/8/8/8/3p4/8/8/4K3 w - - 0 1", PASSED_PAWN + 4), -1);
    }

    #[test]
    fn pawn_structure() {
        assert_eq!(count("4k3/8/8/8/8/3P4/3P4/4K3 w - - 0 1", DOUBLED_PAWN), 1);
        assert_eq!(count("4k3/8/8/8/8/3P4/3P4/4K3 w - - 0 1", ISOLATED_PAWN), 2);
        assert_eq!(count("4k3/8/8/8/8/8/3PP3/4K3 w - - 0 1", ISOLATED_PAWN), 0);
    }

    #[test]
    fn bishop_pair_and_rooks() {
        assert_eq!(count("4k3/8/8/8/8/8/8/2B1KB2 w - - 0 1", BISHOP_PAIR), 1);
        // rook on d1: open file; with only a white pawn on d2 it would be closed for it
        assert_eq!(count("4k3/8/8/8/8/8/4P3/3RK3 w - - 0 1", ROOK_OPEN_FILE), 1);
        assert_eq!(count("4k3/3p4/8/8/8/8/8/3RK3 w - - 0 1", ROOK_SEMI_OPEN_FILE), 1);
    }

    #[test]
    fn mobility_and_king_safety() {
        // knight on d4: 8 squares, but c6 and e6 are attacked by the pawn on d7
        assert_eq!(count("4k3/3p4/8/8/3N4/8/8/4K3 w - - 0 1", MOBILITY), 6);
        // rook on h1 giving check to the king on h8: h7 and h8 are in the king zone (g7, g8 are not in reach)
        assert_eq!(count("7k/8/8/8/8/8/8/4K2R b - - 0 1", KING_ATTACK + 2), 2);
        // castled king with three pawns in front, against a lone king
        assert_eq!(count("4k3/8/8/8/8/8/5PPP/6K1 w - - 0 1", PAWN_SHIELD), 3);
        assert_eq!(count("4k3/8/8/8/8/8/5PPP/6K1 w - - 0 1", KING_OPEN_FILE), -1);
    }
}
