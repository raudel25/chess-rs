//! Board drawing and interaction (click or drag, promotion, animation).

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Image, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, vec2,
};
use serde::{Deserialize, Serialize};
use shakmaty::{Chess, Color, File, Move, Piece, Position, Rank, Role, Square};

use super::pieces;

const ANIMATION: Duration = Duration::from_millis(180);
const PROMOTION_ROLES: [Role; 4] = [Role::Queen, Role::Knight, Role::Rook, Role::Bishop];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoardTheme {
    Wood,
    Green,
    Blue,
}

impl BoardTheme {
    pub const ALL: [BoardTheme; 3] = [BoardTheme::Wood, BoardTheme::Green, BoardTheme::Blue];

    pub fn name(self) -> &'static str {
        match self {
            BoardTheme::Wood => "Madera",
            BoardTheme::Green => "Verde",
            BoardTheme::Blue => "Azul",
        }
    }

    /// (light square, dark square)
    pub fn colors(self) -> (Color32, Color32) {
        match self {
            BoardTheme::Wood => (Color32::from_rgb(240, 217, 181), Color32::from_rgb(181, 136, 99)),
            BoardTheme::Green => (Color32::from_rgb(235, 236, 208), Color32::from_rgb(115, 149, 82)),
            BoardTheme::Blue => (Color32::from_rgb(222, 227, 230), Color32::from_rgb(140, 162, 173)),
        }
    }
}

pub struct BoardOptions {
    pub flipped: bool,
    pub theme: BoardTheme,
    pub show_coordinates: bool,
    pub show_legal_moves: bool,
    /// The human may move the pieces of this color.
    pub interactive: Option<Color>,
    /// Arrows drawn over the board (hint, move the engine is considering).
    pub arrows: Vec<(Move, Color32)>,
}

#[derive(Default)]
pub struct BoardState {
    selected: Option<Square>,
    dragging: Option<Square>,
    /// Origin and target of a promotion waiting for the piece choice.
    promotion: Option<(Square, Square)>,
    animation: Option<(Move, Instant)>,
}

impl BoardState {
    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.dragging = None;
        self.promotion = None;
    }

    /// Animates a move that was just played (the piece is already on its target).
    pub fn animate(&mut self, m: Move) {
        self.animation = Some((m, Instant::now()));
    }

    pub fn is_animating(&self) -> bool {
        self.animation.is_some_and(|(_, t)| t.elapsed() < ANIMATION)
    }
}

struct Geometry {
    rect: Rect,
    square: f32,
    flipped: bool,
}

impl Geometry {
    fn square_rect(&self, sq: Square) -> Rect {
        let (file, rank) = (sq.file().to_u32() as f32, sq.rank().to_u32() as f32);
        let (col, row) = if self.flipped { (7.0 - file, rank) } else { (file, 7.0 - rank) };
        Rect::from_min_size(self.rect.min + vec2(col, row) * self.square, Vec2::splat(self.square))
    }

    fn square_at(&self, p: Pos2) -> Option<Square> {
        if !self.rect.contains(p) {
            return None;
        }
        let rel = (p - self.rect.min) / self.square;
        let (col, row) = ((rel.x as u32).min(7), (rel.y as u32).min(7));
        let (file, rank) = if self.flipped { (7 - col, row) } else { (col, 7 - row) };
        Some(Square::from_coords(File::new(file), Rank::new(rank)))
    }
}

fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// Target square of the king. For castling shakmaty uses the rook's square as `to()`,
/// but on the board the king ends up on g1/c1 (or g8/c8).
fn destination(m: Move) -> Square {
    match m.castling_side() {
        Some(side) => Square::from_coords(side.king_to_file(), m.to().rank()),
        None => m.to(),
    }
}

/// Pieces moved by a move (origin, target): two when castling.
fn displacements(m: Move) -> Vec<(Square, Square)> {
    match (m.from(), m.castling_side()) {
        (Some(king), Some(side)) => {
            let rank = king.rank();
            vec![
                (king, Square::from_coords(side.king_to_file(), rank)),
                (m.to(), Square::from_coords(side.rook_to_file(), rank)),
            ]
        }
        (Some(from), None) => vec![(from, m.to())],
        (None, _) => Vec::new(),
    }
}

/// The move goes from `from` to `to`, accepting for castling either the king's final square or the rook's.
fn goes_to(m: &Move, from: Square, to: Square) -> bool {
    m.from() == Some(from) && (destination(*m) == to || m.to() == to)
}

/// Arrow from square to square, with its tip at the center of the target square.
fn draw_arrow(painter: &Painter, from: Pos2, to: Pos2, square: f32, color: Color32) {
    let delta = to - from;
    if delta.length() < 1.0 {
        return;
    }
    let dir = delta.normalized();
    let normal = vec2(-dir.y, dir.x);
    let head_len = square * 0.38;
    let shaft_end = to - dir * head_len;
    painter.line_segment([from + dir * square * 0.12, shaft_end], Stroke::new(square * 0.15, color));
    let half_head = square * 0.22;
    painter.add(Shape::convex_polygon(vec![to, shaft_end + normal * half_head, shaft_end - normal * half_head], color, Stroke::NONE));
}

/// Draws the board in `rect`. Returns the move the human completed, if any.
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    pos: &Chess,
    last_move: Option<Move>,
    opts: &BoardOptions,
    state: &mut BoardState,
) -> Option<Move> {
    let geo = Geometry { rect, square: rect.width() / 8.0, flipped: opts.flipped };
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect.expand(geo.square));
    let (light, dark) = opts.theme.colors();

    let interactive = opts.interactive.filter(|c| *c == pos.turn());
    if interactive.is_none() {
        state.clear_selection();
    }
    let legal = if interactive.is_some() { pos.legal_moves() } else { Default::default() };
    let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));

    // squares
    for sq in Square::ALL {
        let r = geo.square_rect(sq);
        let is_light = (sq.file().to_u32() + sq.rank().to_u32()) % 2 == 1;
        painter.rect_filled(r, CornerRadius::ZERO, if is_light { light } else { dark });
    }

    // last move
    if let Some(m) = last_move {
        let highlight = Color32::from_rgba_unmultiplied(255, 221, 51, 95);
        for sq in m.from().into_iter().chain([destination(m)]) {
            painter.rect_filled(geo.square_rect(sq), CornerRadius::ZERO, highlight);
        }
    }

    // king in check
    if pos.is_check() {
        if let Some(king) = pos.board().king_of(pos.turn()) {
            let r = geo.square_rect(king);
            for i in 0..8 {
                let t = i as f32 / 8.0;
                painter.circle_filled(r.center(), geo.square * (0.62 - 0.07 * i as f32), with_alpha(Color32::RED, (25.0 + 60.0 * t) as u8));
            }
        }
    }

    // selection and legal moves
    if let Some(sel) = state.selected {
        painter.rect_filled(geo.square_rect(sel), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(20, 110, 60, 110));
        if opts.show_legal_moves {
            for m in legal.iter().filter(|m| m.from() == Some(sel)) {
                let r = geo.square_rect(destination(*m));
                let dot = Color32::from_rgba_unmultiplied(20, 40, 20, 70);
                if m.is_capture() {
                    painter.circle_stroke(r.center(), geo.square * 0.43, Stroke::new(geo.square * 0.08, dot));
                } else {
                    painter.circle_filled(r.center(), geo.square * 0.15, dot);
                }
            }
        }
    }

    // square under the pointer while dragging
    if state.dragging.is_some() {
        if let Some(sq) = pointer.and_then(|p| geo.square_at(p)) {
            painter.rect_stroke(geo.square_rect(sq), CornerRadius::ZERO, Stroke::new(3.0, with_alpha(Color32::WHITE, 170)), StrokeKind::Inside);
        }
    }

    // coordinates
    if opts.show_coordinates {
        let font = FontId::proportional((geo.square * 0.18).clamp(9.0, 16.0));
        for i in 0..8u32 {
            let file = File::new(i);
            let rank = Rank::new(i);
            let bottom = Square::from_coords(file, if opts.flipped { Rank::Eighth } else { Rank::First });
            let r = geo.square_rect(bottom);
            let color = if (bottom.file().to_u32() + bottom.rank().to_u32()) % 2 == 1 { dark } else { light };
            painter.text(r.right_bottom() + vec2(-3.0, -1.0), Align2::RIGHT_BOTTOM, file.char(), font.clone(), color);

            let left = Square::from_coords(if opts.flipped { File::H } else { File::A }, rank);
            let r = geo.square_rect(left);
            let color = if (left.file().to_u32() + left.rank().to_u32()) % 2 == 1 { dark } else { light };
            painter.text(r.left_top() + vec2(3.0, 1.0), Align2::LEFT_TOP, rank.char(), font.clone(), color);
        }
    }

    // pieces
    let animation = state.animation.filter(|(_, t)| t.elapsed() < ANIMATION);
    if animation.is_none() {
        state.animation = None;
    }
    let moving = animation.map(|(m, _)| displacements(m)).unwrap_or_default();
    for (sq, piece) in pos.board().clone() {
        if state.dragging == Some(sq) || moving.iter().any(|&(_, to)| to == sq) {
            continue;
        }
        Image::new(pieces::image(piece)).paint_at(ui, geo.square_rect(sq));
    }
    if let Some((_, started)) = animation {
        let t = ease_out(started.elapsed().as_secs_f32() / ANIMATION.as_secs_f32());
        for &(from, to) in &moving {
            if let Some(piece) = pos.board().piece_at(to) {
                let a = geo.square_rect(from).min;
                let b = geo.square_rect(to).min;
                let r = Rect::from_min_size(a + (b - a) * t, Vec2::splat(geo.square));
                Image::new(pieces::image(piece)).paint_at(ui, r);
            }
        }
        ui.ctx().request_repaint();
    }

    for &(m, color) in &opts.arrows {
        if let Some(from) = m.from() {
            draw_arrow(&painter, geo.square_rect(from).center(), geo.square_rect(destination(m)).center(), geo.square, color);
        }
    }

    let mut result = None;

    // promotion: menu over the target file
    if let Some((from, to)) = state.promotion {
        painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(110));
        let color = pos.turn();
        let mut chosen = None;
        for (i, role) in PROMOTION_ROLES.into_iter().enumerate() {
            // the options go from the promotion rank towards the center
            let step = if (color == Color::White) != opts.flipped { i as f32 } else { -(i as f32) };
            let r = geo.square_rect(to).translate(vec2(0.0, step * geo.square));
            let hovered = pointer.is_some_and(|p| r.contains(p));
            painter.circle_filled(r.center(), geo.square * 0.48, if hovered { Color32::from_rgb(255, 196, 64) } else { Color32::from_gray(225) });
            Image::new(pieces::image(Piece { color, role })).paint_at(ui, r.shrink(geo.square * 0.06));
            if response.clicked() && hovered {
                chosen = Some(role);
            }
        }
        if response.clicked() {
            if let Some(role) = chosen {
                result = legal.iter().find(|m| m.from() == Some(from) && m.to() == to && m.promotion() == Some(role)).copied();
            }
            state.clear_selection();
        }
        return result;
    }

    // interaction
    if let Some(color) = interactive {
        let own_piece = |sq: Square| pos.board().color_at(sq) == Some(color);
        let try_move = |state: &mut BoardState, from: Square, to: Square| -> Option<Move> {
            let candidates: Vec<Move> = legal.iter().filter(|m| goes_to(m, from, to)).copied().collect();
            match candidates.len() {
                0 => None,
                1 => {
                    state.clear_selection();
                    Some(candidates[0])
                }
                _ => {
                    state.promotion = Some((from, to));
                    state.dragging = None;
                    None
                }
            }
        };

        if response.drag_started() {
            if let Some(sq) = pointer.and_then(|p| geo.square_at(p)).filter(|&sq| own_piece(sq)) {
                state.selected = Some(sq);
                state.dragging = Some(sq);
            }
        }
        if response.drag_stopped() {
            if let (Some(from), Some(to)) = (state.dragging.take(), pointer.and_then(|p| geo.square_at(p))) {
                if from != to {
                    result = try_move(state, from, to);
                    if result.is_none() && state.promotion.is_none() {
                        state.selected = None;
                    }
                }
            }
        }
        if response.clicked() {
            if let Some(sq) = pointer.and_then(|p| geo.square_at(p)) {
                match state.selected {
                    // an own rook is a valid target when the selected king can castle
                    Some(from) if from != sq && (!own_piece(sq) || legal.iter().any(|m| m.is_castle() && goes_to(m, from, sq))) => {
                        result = try_move(state, from, sq);
                        if result.is_none() && state.promotion.is_none() {
                            state.selected = None;
                        }
                    }
                    Some(from) if from == sq => state.selected = None,
                    _ => state.selected = own_piece(sq).then_some(sq),
                }
            }
        }

        // dragged piece following the pointer
        if let (Some(from), Some(p)) = (state.dragging, pointer) {
            if let Some(piece) = pos.board().piece_at(from) {
                let size = geo.square * 1.12;
                Image::new(pieces::image(piece)).paint_at(ui, Rect::from_center_size(p, Vec2::splat(size)));
            }
        }
        if response.hovered() {
            let hover_piece = pointer.and_then(|p| geo.square_at(p)).is_some_and(own_piece);
            if state.dragging.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if hover_piece {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
    }

    result
}

/// Draws a small piece at the given position (for icons and captured pieces).
pub fn piece_icon(ui: &Ui, piece: Piece, center: Pos2, size: f32) {
    Image::new(pieces::image(piece)).paint_at(ui, Rect::from_center_size(center, Vec2::splat(size)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::fen::Fen;
    use shakmaty::CastlingMode;

    fn castles(fen: &str) -> Vec<Move> {
        let pos: Chess = Fen::from_ascii(fen.as_bytes()).unwrap().into_position(CastlingMode::Standard).unwrap();
        pos.legal_moves().into_iter().filter(|m| m.is_castle()).collect()
    }

    #[test]
    fn castling_targets_king_square() {
        let moves = castles("r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R w KQkq - 0 1");
        assert_eq!(moves.len(), 2);
        for m in &moves {
            let king_to = destination(*m);
            assert!(king_to == Square::G1 || king_to == Square::C1);
            // dropping the king on its final square or on the rook both work
            assert!(goes_to(m, Square::E1, king_to));
            assert!(goes_to(m, Square::E1, m.to()));
        }
        let short = moves.iter().find(|m| destination(**m) == Square::G1).unwrap();
        assert_eq!(displacements(*short), vec![(Square::E1, Square::G1), (Square::H1, Square::F1)]);
    }

    #[test]
    fn castling_for_black() {
        let moves = castles("r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R b KQkq - 0 1");
        let targets: Vec<Square> = moves.iter().map(|m| destination(*m)).collect();
        assert!(targets.contains(&Square::G8) && targets.contains(&Square::C8));
    }
}
