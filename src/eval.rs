//! Evaluacion estatica: tablas PeSTO por fase de la partida (medio juego y final),
//! estructura de peones, pareja de alfiles y torres en columnas abiertas.
//!
//! Tablas y valores de PeSTO (Ronald Friederich, a partir de Rofchade), tomados de
//! https://www.chessprogramming.org/PeSTO%27s_Evaluation_Function

use std::sync::LazyLock;

use shakmaty::{Bitboard, Board, Chess, Color, File, Position, Role, Square};

pub const MATE_SCORE: i32 = 100_000;
pub const INF: i32 = 1_000_000;

/// Un mate a `ply` jugadas o menos de distancia se reconoce por estar cerca de `MATE_SCORE`.
pub const MATE_THRESHOLD: i32 = MATE_SCORE - 1_000;

/// Valor aproximado de cada pieza, para ordenar jugadas y podar en la busqueda.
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

/// Puntuacion separada de medio juego y final.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Phased {
    mg: i32,
    eg: i32,
}

const fn phased(mg: i32, eg: i32) -> Phased {
    Phased { mg, eg }
}

impl std::ops::AddAssign for Phased {
    fn add_assign(&mut self, other: Phased) {
        self.mg += other.mg;
        self.eg += other.eg;
    }
}

impl std::ops::Mul<i32> for Phased {
    type Output = Phased;
    fn mul(self, n: i32) -> Phased {
        phased(self.mg * n, self.eg * n)
    }
}

const ROLES: [Role; 6] = [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen, Role::King];
const MG_VALUE: [i32; 6] = [82, 337, 365, 477, 1025, 0];
const EG_VALUE: [i32; 6] = [94, 281, 297, 512, 936, 0];
/// Peso de cada pieza en la fase de la partida: 24 con todas las piezas, 0 sin piezas.
const PHASE_WEIGHT: [i32; 6] = [0, 1, 1, 2, 4, 0];
const MAX_PHASE: i32 = 24;

const DOUBLED_PAWN: Phased = phased(-10, -20);
const ISOLATED_PAWN: Phased = phased(-12, -15);
/// Bonus del peon pasado segun su fila contada desde su propio lado.
const PASSED_PAWN: [Phased; 8] = [
    phased(0, 0),
    phased(0, 10),
    phased(5, 15),
    phased(10, 25),
    phased(20, 45),
    phased(35, 75),
    phased(60, 120),
    phased(0, 0),
];
const BISHOP_PAIR: Phased = phased(30, 50);
const ROOK_OPEN_FILE: Phased = phased(25, 10);
const ROOK_SEMI_OPEN_FILE: Phased = phased(12, 6);

// Tablas desde la perspectiva de las blancas con la fila 8 primero (indice 0 = a8).
#[rustfmt::skip]
const MG_PAWN: [i32; 64] = [
       0,    0,    0,    0,    0,    0,    0,    0,
      98,  134,   61,   95,   68,  126,   34,  -11,
      -6,    7,   26,   31,   65,   56,   25,  -20,
     -14,   13,    6,   21,   23,   12,   17,  -23,
     -27,   -2,   -5,   12,   17,    6,   10,  -25,
     -26,   -4,   -4,  -10,    3,    3,   33,  -12,
     -35,   -1,  -20,  -23,  -15,   24,   38,  -22,
       0,    0,    0,    0,    0,    0,    0,    0,
];

#[rustfmt::skip]
const EG_PAWN: [i32; 64] = [
       0,    0,    0,    0,    0,    0,    0,    0,
     178,  173,  158,  134,  147,  132,  165,  187,
      94,  100,   85,   67,   56,   53,   82,   84,
      32,   24,   13,    5,   -2,    4,   17,   17,
      13,    9,   -3,   -7,   -7,   -8,    3,   -1,
       4,    7,   -6,    1,    0,   -5,   -1,   -8,
      13,    8,    8,   10,   13,    0,    2,   -7,
       0,    0,    0,    0,    0,    0,    0,    0,
];

#[rustfmt::skip]
const MG_KNIGHT: [i32; 64] = [
    -167,  -89,  -34,  -49,   61,  -97,  -15, -107,
     -73,  -41,   72,   36,   23,   62,    7,  -17,
     -47,   60,   37,   65,   84,  129,   73,   44,
      -9,   17,   19,   53,   37,   69,   18,   22,
     -13,    4,   16,   13,   28,   19,   21,   -8,
     -23,   -9,   12,   10,   19,   17,   25,  -16,
     -29,  -53,  -12,   -3,   -1,   18,  -14,  -19,
    -105,  -21,  -58,  -33,  -17,  -28,  -19,  -23,
];

#[rustfmt::skip]
const EG_KNIGHT: [i32; 64] = [
     -58,  -38,  -13,  -28,  -31,  -27,  -63,  -99,
     -25,   -8,  -25,   -2,   -9,  -25,  -24,  -52,
     -24,  -20,   10,    9,   -1,   -9,  -19,  -41,
     -17,    3,   22,   22,   22,   11,    8,  -18,
     -18,   -6,   16,   25,   16,   17,    4,  -18,
     -23,   -3,   -1,   15,   10,   -3,  -20,  -22,
     -42,  -20,  -10,   -5,   -2,  -20,  -23,  -44,
     -29,  -51,  -23,  -15,  -22,  -18,  -50,  -64,
];

#[rustfmt::skip]
const MG_BISHOP: [i32; 64] = [
     -29,    4,  -82,  -37,  -25,  -42,    7,   -8,
     -26,   16,  -18,  -13,   30,   59,   18,  -47,
     -16,   37,   43,   40,   35,   50,   37,   -2,
      -4,    5,   19,   50,   37,   37,    7,   -2,
      -6,   13,   13,   26,   34,   12,   10,    4,
       0,   15,   15,   15,   14,   27,   18,   10,
       4,   15,   16,    0,    7,   21,   33,    1,
     -33,   -3,  -14,  -21,  -13,  -12,  -39,  -21,
];

#[rustfmt::skip]
const EG_BISHOP: [i32; 64] = [
     -14,  -21,  -11,   -8,   -7,   -9,  -17,  -24,
      -8,   -4,    7,  -12,   -3,  -13,   -4,  -14,
       2,   -8,    0,   -1,   -2,    6,    0,    4,
      -3,    9,   12,    9,   14,   10,    3,    2,
      -6,    3,   13,   19,    7,   10,   -3,   -9,
     -12,   -3,    8,   10,   13,    3,   -7,  -15,
     -14,  -18,   -7,   -1,    4,   -9,  -15,  -27,
     -23,   -9,  -23,   -5,   -9,  -16,   -5,  -17,
];

#[rustfmt::skip]
const MG_ROOK: [i32; 64] = [
      32,   42,   32,   51,   63,    9,   31,   43,
      27,   32,   58,   62,   80,   67,   26,   44,
      -5,   19,   26,   36,   17,   45,   61,   16,
     -24,  -11,    7,   26,   24,   35,   -8,  -20,
     -36,  -26,  -12,   -1,    9,   -7,    6,  -23,
     -45,  -25,  -16,  -17,    3,    0,   -5,  -33,
     -44,  -16,  -20,   -9,   -1,   11,   -6,  -71,
     -19,  -13,    1,   17,   16,    7,  -37,  -26,
];

#[rustfmt::skip]
const EG_ROOK: [i32; 64] = [
      13,   10,   18,   15,   12,   12,    8,    5,
      11,   13,   13,   11,   -3,    3,    8,    3,
       7,    7,    7,    5,    4,   -3,   -5,   -3,
       4,    3,   13,    1,    2,    1,   -1,    2,
       3,    5,    8,    4,   -5,   -6,   -8,  -11,
      -4,    0,   -5,   -1,   -7,  -12,   -8,  -16,
      -6,   -6,    0,    2,   -9,   -9,  -11,   -3,
      -9,    2,    3,   -1,   -5,  -13,    4,  -20,
];

#[rustfmt::skip]
const MG_QUEEN: [i32; 64] = [
     -28,    0,   29,   12,   59,   44,   43,   45,
     -24,  -39,   -5,    1,  -16,   57,   28,   54,
     -13,  -17,    7,    8,   29,   56,   47,   57,
     -27,  -27,  -16,  -16,   -1,   17,   -2,    1,
      -9,  -26,   -9,  -10,   -2,   -4,    3,   -3,
     -14,    2,  -11,   -2,   -5,    2,   14,    5,
     -35,   -8,   11,    2,    8,   15,   -3,    1,
      -1,  -18,   -9,   10,  -15,  -25,  -31,  -50,
];

#[rustfmt::skip]
const EG_QUEEN: [i32; 64] = [
      -9,   22,   22,   27,   27,   19,   10,   20,
     -17,   20,   32,   41,   58,   25,   30,    0,
     -20,    6,    9,   49,   47,   35,   19,    9,
       3,   22,   24,   45,   57,   40,   57,   36,
     -18,   28,   19,   47,   31,   34,   39,   23,
     -16,  -27,   15,    6,    9,   17,   10,    5,
     -22,  -23,  -30,  -16,  -16,  -23,  -36,  -32,
     -33,  -28,  -22,  -43,   -5,  -32,  -20,  -41,
];

#[rustfmt::skip]
const MG_KING: [i32; 64] = [
     -65,   23,   16,  -15,  -56,  -34,    2,   13,
      29,   -1,  -20,   -7,   -8,   -4,  -38,  -29,
      -9,   24,    2,  -16,  -20,    6,   22,  -22,
     -17,  -20,  -12,  -27,  -30,  -25,  -14,  -36,
     -49,   -1,  -27,  -39,  -46,  -44,  -33,  -51,
     -14,  -14,  -22,  -46,  -44,  -30,  -15,  -27,
       1,    7,   -8,  -64,  -43,  -16,    9,    8,
     -15,   36,   12,  -54,    8,  -28,   24,   14,
];

#[rustfmt::skip]
const EG_KING: [i32; 64] = [
     -74,  -35,  -18,  -18,  -11,   15,    4,  -17,
     -12,   17,   14,   17,   17,   38,   23,   11,
      10,   17,   23,   15,   20,   45,   44,   13,
      -8,   22,   24,   27,   26,   33,   26,    3,
     -18,   -4,   21,   24,   27,   23,    9,  -11,
     -19,   -3,   11,   21,   23,   16,    7,   -9,
     -27,  -11,    4,   13,   14,    4,   -5,  -17,
     -53,  -34,  -21,  -11,  -28,  -14,  -24,  -43,
];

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

const MG_TABLES: [&[i32; 64]; 6] = [&MG_PAWN, &MG_KNIGHT, &MG_BISHOP, &MG_ROOK, &MG_QUEEN, &MG_KING];
const EG_TABLES: [&[i32; 64]; 6] = [&EG_PAWN, &EG_KNIGHT, &EG_BISHOP, &EG_ROOK, &EG_QUEEN, &EG_KING];

/// Tablas precalculadas: valor material + posicional por [color][pieza][casilla] (a1 = 0).
struct Tables {
    piece_square: [[[Phased; 64]; 6]; 2],
    /// Casillas por delante de un peon en su columna y las adyacentes: si no hay peones rivales, es pasado.
    passed_mask: [[Bitboard; 64]; 2],
    adjacent_files: [Bitboard; 8],
}

fn color_index(color: Color) -> usize {
    color.fold_wb(0, 1)
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let mut piece_square = [[[Phased::default(); 64]; 6]; 2];
    let mut passed_mask = [[Bitboard::EMPTY; 64]; 2];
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
            let i = sq.to_usize();
            // las blancas invierten solo la fila: a1 (0) corresponde al indice 56 de la tabla
            let index = if color.is_white() { i ^ 56 } else { i };
            for (r, _) in ROLES.iter().enumerate() {
                piece_square[c][r][i] = phased(MG_VALUE[r] + MG_TABLES[r][index], EG_VALUE[r] + EG_TABLES[r][index]);
            }

            let (file, rank) = (sq.file().to_u32(), sq.rank().to_u32());
            let mut mask = Bitboard::EMPTY;
            for other in Square::ALL {
                let ahead = if color.is_white() { other.rank().to_u32() > rank } else { other.rank().to_u32() < rank };
                if ahead && other.file().to_u32().abs_diff(file) <= 1 {
                    mask.add(other);
                }
            }
            passed_mask[c][i] = mask;
        }
    }
    Tables { piece_square, passed_mask, adjacent_files }
});

/// Terminos de un bando (sin restar los del rival).
fn side_terms(board: &Board, color: Color, t: &Tables) -> Phased {
    let c = color_index(color);
    let ours = board.by_color(color);
    let mut score = Phased::default();

    for role in ROLES {
        let table = &t.piece_square[c][role_index(role)];
        for sq in board.by_role(role) & ours {
            score += table[sq.to_usize()];
        }
    }

    // estructura de peones
    let our_pawns = board.pawns() & ours;
    let their_pawns = board.pawns() & !ours;
    for f in 0..8u32 {
        let on_file = (our_pawns & Bitboard::from_file(File::new(f))).count() as i32;
        if on_file > 1 {
            score += DOUBLED_PAWN * (on_file - 1);
        }
        if on_file > 0 && (our_pawns & t.adjacent_files[f as usize]).is_empty() {
            score += ISOLATED_PAWN * on_file;
        }
    }
    for sq in our_pawns {
        if (their_pawns & t.passed_mask[c][sq.to_usize()]).is_empty() {
            let relative_rank = if color.is_white() { sq.rank().to_u32() } else { 7 - sq.rank().to_u32() };
            score += PASSED_PAWN[relative_rank as usize];
        }
    }

    if (board.bishops() & ours).count() >= 2 {
        score += BISHOP_PAIR;
    }
    for sq in board.rooks() & ours {
        let file = Bitboard::from_file(sq.file());
        if (board.pawns() & file).is_empty() {
            score += ROOK_OPEN_FILE;
        } else if (our_pawns & file).is_empty() {
            score += ROOK_SEMI_OPEN_FILE;
        }
    }
    score
}

/// Fase de la partida: `MAX_PHASE` con todas las piezas, 0 en un final de reyes y peones.
fn game_phase(board: &Board) -> i32 {
    let phase: i32 = ROLES.iter().map(|&role| board.by_role(role).count() as i32 * PHASE_WEIGHT[role_index(role)]).sum();
    phase.min(MAX_PHASE)
}

/// Evaluacion desde la perspectiva de `color`.
pub fn material_position(board: &Board, color: Color) -> i32 {
    let t = &*TABLES;
    let white = side_terms(board, Color::White, t);
    let black = side_terms(board, Color::Black, t);
    let (mg, eg) = (white.mg - black.mg, white.eg - black.eg);
    let phase = game_phase(board);
    let score = (mg * phase + eg * (MAX_PHASE - phase)) / MAX_PHASE;
    color.fold_wb(score, -score)
}

/// Valor material + posicional de una pieza en una casilla, mezclando las fases a partes iguales.
pub fn piece_square(role: Role, color: Color, square: Square) -> i32 {
    let p = TABLES.piece_square[color_index(color)][role_index(role)][square.to_usize()];
    (p.mg + p.eg) / 2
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

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::CastlingMode;
    use shakmaty::fen::Fen;

    fn board(fen: &str) -> Board {
        Fen::from_ascii(fen.as_bytes()).unwrap().into_position::<Chess>(CastlingMode::Standard).unwrap().board().clone()
    }

    #[test]
    fn starting_position_is_balanced() {
        assert_eq!(material_position(&board("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"), Color::White), 0);
    }

    #[test]
    fn phase_goes_from_middlegame_to_endgame() {
        assert_eq!(game_phase(&board("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")), MAX_PHASE);
        assert_eq!(game_phase(&board("4k3/pppp4/8/8/8/8/4PPPP/4K3 w - - 0 1")), 0);
    }

    #[test]
    fn passed_pawn_is_rewarded() {
        // el peon blanco de d5 es igual en ambas; solo cambia si el negro (a6 o c6) lo frena
        let passed = side_terms(&board("4k3/8/p7/3P4/8/8/8/4K3 w - - 0 1"), Color::White, &TABLES);
        let blocked = side_terms(&board("4k3/8/2p5/3P4/8/8/8/4K3 w - - 0 1"), Color::White, &TABLES);
        // d5 es la quinta fila: indice 4 contado desde las blancas
        assert_eq!(passed.mg - blocked.mg, PASSED_PAWN[4].mg);
        assert_eq!(passed.eg - blocked.eg, PASSED_PAWN[4].eg);

        let black = side_terms(&board("4k3/8/8/8/3p4/8/8/4K3 w - - 0 1"), Color::Black, &TABLES);
        let king = TABLES.piece_square[1][role_index(Role::King)][Square::E8.to_usize()];
        let pawn = TABLES.piece_square[1][role_index(Role::Pawn)][Square::D4.to_usize()];
        // peon negro en d4: pasado en su quinta fila (y aislado)
        assert_eq!(black.eg, king.eg + pawn.eg + PASSED_PAWN[4].eg + ISOLATED_PAWN.eg);
    }

    #[test]
    fn doubled_and_isolated_pawns_are_penalized() {
        let healthy = board("4k3/8/8/8/8/8/3PP3/4K3 w - - 0 1");
        let doubled = board("4k3/8/8/8/8/3P4/3P4/4K3 w - - 0 1");
        assert!(side_terms(&doubled, Color::White, &TABLES).eg < side_terms(&healthy, Color::White, &TABLES).eg);
    }

    #[test]
    fn bishop_pair_bonus() {
        let score = side_terms(&board("4k3/8/8/8/8/8/8/2B1KB2 w - - 0 1"), Color::White, &TABLES);
        let t = &TABLES.piece_square[0];
        let (bishop, king) = (role_index(Role::Bishop), role_index(Role::King));
        let tables = t[bishop][Square::C1.to_usize()].mg + t[bishop][Square::F1.to_usize()].mg + t[king][Square::E1.to_usize()].mg;
        assert_eq!(score.mg, tables + BISHOP_PAIR.mg);
    }

    #[test]
    fn rook_on_open_file() {
        // torre en d1: columna abierta; en e1 (con peon propio en e2): ni abierta ni semiabierta
        let open = side_terms(&board("4k3/8/8/8/8/8/4P3/3RK3 w - - 0 1"), Color::White, &TABLES);
        let t = &TABLES.piece_square[0];
        let base = t[role_index(Role::Rook)][Square::D1.to_usize()].mg
            + t[role_index(Role::King)][Square::E1.to_usize()].mg
            + t[role_index(Role::Pawn)][Square::E2.to_usize()].mg
            + ISOLATED_PAWN.mg
            + PASSED_PAWN[1].mg;
        assert_eq!(open.mg, base + ROOK_OPEN_FILE.mg);
    }
}
