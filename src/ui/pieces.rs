//! Imagenes SVG de las piezas (set Cburnett, Wikimedia Commons).

use eframe::egui::{ImageSource, include_image};
use shakmaty::{Color, Piece, Role};

pub fn image(piece: Piece) -> ImageSource<'static> {
    match (piece.color, piece.role) {
        (Color::White, Role::King) => include_image!("../../assets/pieces/Chess_klt45.svg"),
        (Color::White, Role::Queen) => include_image!("../../assets/pieces/Chess_qlt45.svg"),
        (Color::White, Role::Rook) => include_image!("../../assets/pieces/Chess_rlt45.svg"),
        (Color::White, Role::Bishop) => include_image!("../../assets/pieces/Chess_blt45.svg"),
        (Color::White, Role::Knight) => include_image!("../../assets/pieces/Chess_nlt45.svg"),
        (Color::White, Role::Pawn) => include_image!("../../assets/pieces/Chess_plt45.svg"),
        (Color::Black, Role::King) => include_image!("../../assets/pieces/Chess_kdt45.svg"),
        (Color::Black, Role::Queen) => include_image!("../../assets/pieces/Chess_qdt45.svg"),
        (Color::Black, Role::Rook) => include_image!("../../assets/pieces/Chess_rdt45.svg"),
        (Color::Black, Role::Bishop) => include_image!("../../assets/pieces/Chess_bdt45.svg"),
        (Color::Black, Role::Knight) => include_image!("../../assets/pieces/Chess_ndt45.svg"),
        (Color::Black, Role::Pawn) => include_image!("../../assets/pieces/Chess_pdt45.svg"),
    }
}
