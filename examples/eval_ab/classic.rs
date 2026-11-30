//! Evaluacion estatica: material + tablas posicionales.

use shakmaty::{Board, Chess, Color, Position, Role, Square};

pub const MATE_SCORE: i32 = 100_000;
pub const INF: i32 = 1_000_000;

/// Un mate a `ply` jugadas o menos de distancia se reconoce por estar cerca de `MATE_SCORE`.
pub const MATE_THRESHOLD: i32 = MATE_SCORE - 1_000;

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

// Tablas escritas desde la perspectiva de las blancas con la fila 8 primero (indice 0 = a8).
#[rustfmt::skip]
const PAWNS: [i32; 64] = [
     0,  0,   0,   0,   0,   0,  0,  0,
    50, 50,  50,  50,  50,  50, 50, 50,
    10, 10,  20,  45,  35,  20, 10, 10,
     5,  5,  10,  42,  42,  10,  5,  5,
     0,  0,   0,  40,  40,   0,  0,  0,
     5, -5, -10,   0,   0, -10, -5,  5,
     5, 10,  10, -50, -50,  10, 10,  5,
     0,  0,   0,   0,   0,   0,  0,  0,
];

#[rustfmt::skip]
const KNIGHTS: [i32; 64] = [
    -50, -40, -30, -30, -30, -30, -40, -50,
    -40, -20,   0,   0,   0,   0, -20, -40,
    -30,   0,  10,  15,  15,  10,   0, -30,
    -30,   5,  15,  20,  20,  15,   5, -30,
    -30,   0,  15,  20,  20,  15,   0, -30,
    -30,   5,  10,  15,  15,  10,   5, -30,
    -40, -20,   0,   5,   5,   0, -20, -40,
    -50, -40, -30, -30, -30, -30, -40, -50,
];

#[rustfmt::skip]
const BISHOPS: [i32; 64] = [
    -20, -10, -10, -10, -10, -10, -10, -20,
    -10,   0,   0,   0,   0,   0,   0, -10,
    -10,   0,   5,  10,  10,   5,   0, -10,
    -10,   5,   5,  10,  10,   5,   5, -10,
    -10,   0,  10,  10,  10,  10,   0, -10,
    -10,  10,  10,  10,  10,  10,  10, -10,
    -10,   5,   0,   0,   0,   0,   5, -10,
    -20, -10, -10, -10, -10, -10, -10, -20,
];

#[rustfmt::skip]
const ROOKS: [i32; 64] = [
     0,  0,  0,  0,  0,  0,  0,  0,
     5, 10, 10, 10, 10, 10, 10,  5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
     0,  0,  0,  5,  5,  0,  0,  0,
];

#[rustfmt::skip]
const QUEENS: [i32; 64] = [
    -20, -10, -10, -5, -5, -10, -10, -20,
    -10,   0,   0,  0,  0,   0,   0, -10,
    -10,   0,   5,  5,  5,   5,   0, -10,
     -5,   0,   5,  5,  5,   5,   0,  -5,
      0,   0,   5,  5,  5,   5,   0,  -5,
    -10,   5,   5,  5,  5,   5,   0, -10,
    -10,   0,   5,  0,  0,   0,   0, -10,
    -20, -10, -10, -5, -5, -10, -10, -20,
];

#[rustfmt::skip]
const KINGS: [i32; 64] = [
    -30, -40, -40, -50, -50, -40, -40, -30,
    -30, -40, -40, -50, -50, -40, -40, -30,
    -30, -40, -40, -50, -50, -40, -40, -30,
    -30, -40, -40, -50, -50, -40, -40, -30,
    -20, -30, -30, -40, -40, -30, -30, -20,
    -10, -20, -20, -20, -20, -20, -20, -10,
     20,  20,   0,   0,   0,   0,  20,  20,
     20,  30,  10,   0,   0,  10,  30,  20,
];

const fn table(role: Role) -> &'static [i32; 64] {
    match role {
        Role::Pawn => &PAWNS,
        Role::Knight => &KNIGHTS,
        Role::Bishop => &BISHOPS,
        Role::Rook => &ROOKS,
        Role::Queen => &QUEENS,
        Role::King => &KINGS,
    }
}

/// Valor material + posicional de una pieza en una casilla (a1 = 0).
#[inline]
pub fn piece_square(role: Role, color: Color, square: Square) -> i32 {
    let sq = square.to_usize();
    // las blancas invierten solo la fila: a1 (0) corresponde al indice 56 de la tabla
    let index = if color.is_white() { sq ^ 56 } else { sq };
    piece_value(role) + table(role)[index]
}

/// Material y posicion desde la perspectiva de `color`.
pub fn material_position(board: &Board, color: Color) -> i32 {
    let mut score = 0;
    for role in Role::ALL {
        let pieces = board.by_role(role);
        for square in pieces & board.by_color(color) {
            score += piece_square(role, color, square);
        }
        for square in pieces & board.by_color(!color) {
            score -= piece_square(role, !color, square);
        }
    }
    score
}

/// Evaluacion estatica desde la perspectiva del jugador que mueve (sin detectar fin de partida).
#[inline]
pub fn evaluate_static(pos: &Chess) -> i32 {
    material_position(pos.board(), pos.turn())
}

/// Evaluacion completa desde la perspectiva de `color`, detectando mate y tablas.
pub fn evaluate_game(pos: &Chess, color: Color) -> i32 {
    if pos.is_checkmate() {
        return if pos.turn() == color { -MATE_SCORE } else { MATE_SCORE };
    }
    if pos.is_stalemate() || pos.is_insufficient_material() {
        return 0;
    }
    material_position(pos.board(), color)
}
