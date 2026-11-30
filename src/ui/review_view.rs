//! Drawing of the post-game review: evaluation graph and per-side summary.

use chess_rs::review::{GameReview, Judgement, winning_chances};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Sense, Shape, Stroke, Ui, pos2, vec2};
use shakmaty::Color;

use super::i18n::Tr;

pub fn judgement_color(judgement: Judgement) -> Color32 {
    match judgement {
        Judgement::Inaccuracy => Color32::from_rgb(240, 200, 80),
        Judgement::Mistake => Color32::from_rgb(240, 140, 60),
        Judgement::Blunder => Color32::from_rgb(235, 80, 70),
    }
}

/// Evaluation graph (White's winning chances per position). Returns the clicked position, if any.
pub fn eval_graph(ui: &mut Ui, review: &GameReview, current: usize) -> Option<usize> {
    let height = 90.0;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(52, 52, 56));

    let n = review.evals.len().max(2);
    let x = |i: usize| rect.left() + rect.width() * i as f32 / (n - 1) as f32;
    // +1 (White winning) at the top, -1 at the bottom
    let y = |chances: f32| rect.center().y - chances * rect.height() * 0.46;
    let points: Vec<Pos2> = review.evals.iter().enumerate().map(|(i, e)| pos2(x(i), y(winning_chances(e.white_cp())))).collect();

    // White's area, from the curve down to the bottom edge: one quad per segment keeps every
    // polygon convex
    for pair in points.windows(2) {
        let quad = vec![pair[0], pair[1], pos2(pair[1].x, rect.bottom()), pos2(pair[0].x, rect.bottom())];
        painter.add(Shape::convex_polygon(quad, Color32::from_gray(225), Stroke::NONE));
    }
    painter.line_segment([pos2(rect.left(), rect.center().y), pos2(rect.right(), rect.center().y)], Stroke::new(1.0, Color32::from_gray(120)));
    painter.add(Shape::line(points.clone(), Stroke::new(1.5, Color32::from_rgb(120, 92, 30))));

    for (i, review_move) in review.moves.iter().enumerate() {
        if let Some(judgement) = review_move.judgement {
            painter.circle_filled(points[i + 1], 3.5, judgement_color(judgement));
        }
    }
    let cx = x(current.min(review.evals.len() - 1));
    painter.line_segment([pos2(cx, rect.top()), pos2(cx, rect.bottom())], Stroke::new(1.5, Color32::from_rgb(255, 196, 64)));

    let pointer = response.interact_pointer_pos().filter(|_| response.clicked())?;
    let i = ((pointer.x - rect.left()) / rect.width() * (n - 1) as f32).round() as usize;
    Some(i.min(review.evals.len() - 1))
}

/// Accuracy, mistakes and average centipawn loss of both sides.
pub fn summary(ui: &mut Ui, review: &GameReview, tr: Tr, muted: Color32) {
    egui::Grid::new("review-summary").num_columns(6).spacing(vec2(10.0, 4.0)).show(ui, |ui| {
        ui.label("");
        ui.label(egui::RichText::new(tr.accuracy()).color(muted));
        for judgement in [Judgement::Inaccuracy, Judgement::Mistake, Judgement::Blunder] {
            ui.label(egui::RichText::new(judgement.symbol()).color(judgement_color(judgement)).strong()).on_hover_text(tr.judgement(judgement));
        }
        ui.label(egui::RichText::new(tr.acpl()).color(muted)).on_hover_text(tr.acpl_help());
        ui.end_row();
        for color in Color::ALL {
            let s = review.summary(color);
            ui.label(tr.color(color));
            ui.label(egui::RichText::new(format!("{:.0}%", s.accuracy)).strong());
            ui.label(s.inaccuracies.to_string());
            ui.label(s.mistakes.to_string());
            ui.label(s.blunders.to_string());
            ui.label(format!("{:.0}", s.acpl));
            ui.end_row();
        }
    });
}

/// Small progress bar for the running review.
pub fn progress(ui: &mut Ui, done: usize, total: usize, label: &str) {
    let fraction = if total == 0 { 0.0 } else { done as f32 / total as f32 };
    ui.add(egui::ProgressBar::new(fraction).text(format!("{label} {done}/{total}")));
}
