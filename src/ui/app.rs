//! Aplicacion principal: panel de control, tablero y motores en segundo plano.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chess_rs::game::{Game, GameStatus};
use chess_rs::{Engine, PlayerKind, Score, SearchInfo};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, RichText, Stroke, StrokeKind, Ui,
    Vec2, vec2,
};
use serde::{Deserialize, Serialize};
use shakmaty::{Color, Move, Piece, Position, Role};

use super::board::{self, BoardOptions, BoardState, BoardTheme};

/// Pausa minima entre jugadas de motores, para poder seguir la partida.
const MIN_ENGINE_DELAY: Duration = Duration::from_millis(350);

const ACCENT: Color32 = Color32::from_rgb(255, 196, 64);
const PANEL_BG: Color32 = Color32::from_rgb(30, 31, 36);
const CARD_BG: Color32 = Color32::from_rgb(40, 42, 48);
const APP_BG: Color32 = Color32::from_rgb(22, 23, 27);
const MUTED: Color32 = Color32::from_rgb(150, 154, 165);

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    white: PlayerKind,
    black: PlayerKind,
    time_per_move: f32,
    stockfish_skill: u8,
    flipped: bool,
    theme: BoardTheme,
    show_coordinates: bool,
    show_legal_moves: bool,
    show_eval_bar: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            white: PlayerKind::Human,
            black: PlayerKind::MiniMax,
            time_per_move: 1.0,
            stockfish_skill: 5,
            flipped: false,
            theme: BoardTheme::Wood,
            show_coordinates: true,
            show_legal_moves: true,
            show_eval_bar: true,
        }
    }
}

impl Settings {
    fn player(&self, color: Color) -> PlayerKind {
        color.fold_wb(self.white, self.black)
    }

    fn player_mut(&mut self, color: Color) -> &mut PlayerKind {
        match color {
            Color::White => &mut self.white,
            Color::Black => &mut self.black,
        }
    }
}

enum EngineMsg {
    Info(SearchInfo),
    Done(Option<Move>),
}

struct EngineJob {
    rx: Receiver<EngineMsg>,
    stop: Arc<AtomicBool>,
    ply: usize,
    color: Color,
    started: Instant,
}

type SharedEngine = Arc<Mutex<Box<dyn Engine>>>;

pub struct ChessApp {
    settings: Settings,
    game: Game,
    engines: [Option<SharedEngine>; 2],
    job: Option<EngineJob>,
    /// Ultima informacion de cada motor (blancas, negras).
    info: [Option<SearchInfo>; 2],
    /// Evaluacion mas reciente desde la perspectiva de las blancas.
    eval: Option<Score>,
    board: BoardState,
    /// `Some(ply)` cuando se revisa una posicion anterior.
    view_ply: Option<usize>,
    paused: bool,
    last_move_at: Instant,
    error: Option<String>,
    scroll_moves: bool,
}

fn index(color: Color) -> usize {
    color.fold_wb(0, 1)
}

fn color_name(color: Color) -> &'static str {
    color.fold_wb("Blancas", "Negras")
}

fn format_score(score: Score) -> String {
    match score {
        Score::Cp(cp) => format!("{:+.2}", cp as f32 / 100.0),
        Score::Mate(n) if n > 0 => format!("M{n}"),
        Score::Mate(n) => format!("-M{}", -n),
    }
}

fn format_count(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.2}M", n as f64 / 1e6),
    }
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(CARD_BG)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(11.5).color(MUTED).strong());
}

impl ChessApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> ChessApp {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        let settings: Settings = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default();
        let mut app = ChessApp {
            settings,
            game: Game::default(),
            engines: [None, None],
            job: None,
            info: [None, None],
            eval: None,
            board: BoardState::default(),
            view_ply: None,
            paused: false,
            last_move_at: Instant::now(),
            error: None,
            scroll_moves: false,
        };
        app.new_game();
        app
    }

    fn cancel_job(&mut self) {
        if let Some(job) = self.job.take() {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    fn create_engine(&mut self, color: Color) {
        let kind = self.settings.player(color);
        self.engines[index(color)] = match kind.create_engine(self.settings.stockfish_skill) {
            Ok(engine) => engine.map(|e| Arc::new(Mutex::new(e))),
            Err(e) => {
                self.error = Some(format!("{kind}: {e}"));
                *self.settings.player_mut(color) = PlayerKind::Human;
                None
            }
        };
        self.info[index(color)] = None;
    }

    fn new_game(&mut self) {
        self.cancel_job();
        self.game = Game::default();
        self.error = None;
        self.eval = None;
        self.view_ply = None;
        self.paused = false;
        self.board.clear_selection();
        for color in Color::ALL {
            self.create_engine(color);
        }
        self.last_move_at = Instant::now();
    }

    fn human_count(&self) -> usize {
        Color::ALL.iter().filter(|&&c| self.settings.player(c) == PlayerKind::Human).count()
    }

    fn undo(&mut self) {
        self.cancel_job();
        self.view_ply = None;
        self.board.clear_selection();
        // contra un motor se deshace tambien su respuesta para volver al turno del humano
        let plies = if self.human_count() == 1 { 2 } else { 1 };
        for _ in 0..plies {
            self.game.undo();
        }
        if self.human_count() == 1 && self.settings.player(self.game.current().turn()) != PlayerKind::Human {
            self.game.undo();
        }
        if self.human_count() == 0 {
            self.paused = true;
        }
        self.eval = None;
        self.last_move_at = Instant::now();
    }

    fn play_move(&mut self, m: Move, animate: bool) {
        if self.game.play(m) {
            if animate {
                self.board.animate(m);
            }
            self.last_move_at = Instant::now();
            self.scroll_moves = true;
        }
    }

    /// Lanza el motor del turno actual en otro hilo si corresponde.
    fn maybe_start_engine(&mut self, ctx: &egui::Context) {
        if self.job.is_some() || self.paused || self.game.status().is_over() {
            return;
        }
        let color = self.game.current().turn();
        let Some(engine) = self.engines[index(color)].clone() else { return };
        let delay = MIN_ENGINE_DELAY.saturating_sub(self.last_move_at.elapsed());
        if !delay.is_zero() {
            ctx.request_repaint_after(delay);
            return;
        }

        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let limit = Duration::from_secs_f32(self.settings.time_per_move);
        let game = self.game.clone();
        let (thread_stop, thread_ctx) = (stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
            let info_tx = tx.clone();
            let info_ctx = thread_ctx.clone();
            let m = engine.choose(&game.context(), limit, &thread_stop, &mut |info| {
                let _ = info_tx.send(EngineMsg::Info(info));
                info_ctx.request_repaint();
            });
            let _ = tx.send(EngineMsg::Done(m));
            thread_ctx.request_repaint();
        });
        self.job = Some(EngineJob { rx, stop, ply: self.game.ply(), color, started: Instant::now() });
    }

    fn poll_engine(&mut self) {
        let Some(job) = &self.job else { return };
        let (color, ply) = (job.color, job.ply);
        let mut done = None;
        loop {
            match job.rx.try_recv() {
                Ok(EngineMsg::Info(info)) => {
                    if let Some(score) = info.score {
                        self.eval = Some(color.fold_wb(score, score.negate()));
                    }
                    self.info[index(color)] = Some(info);
                }
                Ok(EngineMsg::Done(m)) => {
                    done = Some(m);
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = Some(None);
                    break;
                }
            }
        }
        if let Some(m) = done {
            self.job = None;
            match m {
                Some(m) if ply == self.game.ply() => self.play_move(m, true),
                Some(_) => {}
                None => {
                    self.error = Some(format!("{} no devolvio ninguna jugada", self.settings.player(color)));
                    self.paused = true;
                }
            }
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let (left, right, home, end, undo, flip, new) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Home) || i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::End) || i.key_pressed(Key::ArrowDown),
                i.modifiers.command && i.key_pressed(Key::Z),
                i.key_pressed(Key::F) && !i.modifiers.command,
                i.modifiers.command && i.key_pressed(Key::N),
            )
        });
        let ply = self.game.ply();
        let current = self.view_ply.unwrap_or(ply);
        if left {
            self.view_ply = Some(current.saturating_sub(1));
        }
        if right && current < ply {
            self.view_ply = (current + 1 < ply).then_some(current + 1);
        }
        if home {
            self.view_ply = Some(0);
        }
        if end {
            self.view_ply = None;
        }
        if undo {
            self.undo();
        }
        if flip {
            self.settings.flipped = !self.settings.flipped;
        }
        if new {
            self.new_game();
        }
    }

    fn side_panel(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            board::piece_icon(ui, Piece { color: Color::White, role: Role::Knight }, ui.cursor().min + vec2(14.0, 14.0), 30.0);
            ui.add_space(34.0);
            ui.label(RichText::new("Ajedrez").size(24.0).strong().color(Color32::WHITE));
        });
        ui.add_space(8.0);

        self.status_card(ui);
        ui.add_space(8.0);
        self.players_card(ui);
        ui.add_space(8.0);
        self.controls(ui);
        ui.add_space(8.0);
        self.moves_card(ui);
    }

    fn status_card(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            let status = self.game.status();
            if status.is_over() {
                let color = if status.winner().is_some() { ACCENT } else { Color32::from_rgb(150, 200, 255) };
                ui.label(RichText::new(status.description()).size(17.0).strong().color(color));
            } else {
                let turn = self.game.current().turn();
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().circle(rect.center(), 6.5, turn.fold_wb(Color32::WHITE, Color32::BLACK), Stroke::new(1.5, MUTED));
                    let check = if self.game.current().is_check() { " · ¡Jaque!" } else { "" };
                    ui.label(RichText::new(format!("Juegan las {}{check}", color_name(turn).to_lowercase())).size(16.0).strong());
                });
                if let Some(job) = &self.job {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0).color(ACCENT));
                        ui.label(
                            RichText::new(format!("{} pensando… {:.1}s", self.settings.player(job.color), job.started.elapsed().as_secs_f32()))
                                .color(MUTED),
                        );
                    });
                } else if self.paused {
                    ui.label(RichText::new("En pausa").color(MUTED));
                }
            }
            if let Some(err) = &self.error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).color(Color32::from_rgb(255, 120, 110)));
            }
        });
    }

    fn players_card(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            section_title(ui, "Jugadores");
            ui.add_space(4.0);
            let mut changed = None;
            egui::Grid::new("players").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
                for color in Color::ALL {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
                        board::piece_icon(ui, Piece { color, role: Role::King }, rect.center(), 24.0);
                        ui.label(color_name(color));
                    });
                    let mut kind = self.settings.player(color);
                    egui::ComboBox::from_id_salt(("player", index(color)))
                        .width(150.0)
                        .selected_text(kind.to_string())
                        .show_ui(ui, |ui| {
                            for k in PlayerKind::ALL {
                                ui.selectable_value(&mut kind, k, k.to_string());
                            }
                        });
                    if kind != self.settings.player(color) {
                        *self.settings.player_mut(color) = kind;
                        changed = Some(color);
                    }
                    ui.end_row();
                }
            });
            if let Some(color) = changed {
                if self.job.as_ref().is_some_and(|j| j.color == color) {
                    self.cancel_job();
                }
                self.error = None;
                self.create_engine(color);
            }

            let uses_time = Color::ALL.iter().any(|&c| self.settings.player(c).uses_time());
            if uses_time {
                ui.add_space(6.0);
                ui.label(RichText::new("Tiempo por jugada").color(MUTED));
                ui.add(egui::Slider::new(&mut self.settings.time_per_move, 0.1..=10.0).logarithmic(true).suffix(" s").max_decimals(1));
            }
            if Color::ALL.iter().any(|&c| self.settings.player(c) == PlayerKind::Stockfish) {
                ui.label(RichText::new("Nivel de Stockfish").color(MUTED));
                let before = self.settings.stockfish_skill;
                ui.add(egui::Slider::new(&mut self.settings.stockfish_skill, 0..=20));
                if before != self.settings.stockfish_skill && !ui.ctx().is_using_pointer() {
                    for color in Color::ALL {
                        if self.settings.player(color) == PlayerKind::Stockfish {
                            self.create_engine(color);
                        }
                    }
                }
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui) {
        let width = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
        let button = |text: &str| egui::Button::new(RichText::new(text).size(14.0)).min_size(vec2(width, 34.0));
        ui.horizontal(|ui| {
            if ui.add(button("⟲  Nueva")).on_hover_text("Nueva partida (Ctrl+N)").clicked() {
                self.new_game();
            }
            let can_undo = self.game.ply() > 0;
            if ui.add_enabled(can_undo, button("↶  Deshacer")).on_hover_text("Deshacer (Ctrl+Z)").clicked() {
                self.undo();
            }
            if ui.add(button("⇅  Girar")).on_hover_text("Girar el tablero (F)").clicked() {
                self.settings.flipped = !self.settings.flipped;
            }
        });
        if self.engines.iter().any(Option::is_some) && !self.game.status().is_over() {
            let text = if self.paused { "▶  Reanudar" } else { "⏸  Pausar" };
            if ui.add(egui::Button::new(RichText::new(text).size(14.0)).min_size(vec2(ui.available_width(), 30.0))).clicked() {
                self.paused = !self.paused;
                if self.paused {
                    self.cancel_job();
                }
            }
        }
    }

    fn moves_card(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, "Jugadas");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ply = self.game.ply();
                    let current = self.view_ply.unwrap_or(ply);
                    let nav = |ui: &mut Ui, text: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::new(text).small()).clicked();
                    if nav(ui, "⏭", current < ply) {
                        self.view_ply = None;
                    }
                    if nav(ui, "▶", current < ply) {
                        self.view_ply = (current + 1 < ply).then_some(current + 1);
                    }
                    if nav(ui, "◀", current > 0) {
                        self.view_ply = Some(current - 1);
                    }
                    if nav(ui, "⏮", current > 0) {
                        self.view_ply = Some(0);
                    }
                });
            });
            ui.add_space(4.0);

            let sans = self.game.sans().to_vec();
            let current = self.view_ply.unwrap_or(sans.len());
            let scroll = std::mem::take(&mut self.scroll_moves);
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 4.0).show(ui, |ui| {
                if sans.is_empty() {
                    ui.label(RichText::new("Todavía no hay jugadas").color(MUTED).italics());
                }
                egui::Grid::new("moves").num_columns(3).striped(true).min_col_width(30.0).spacing(vec2(6.0, 4.0)).show(ui, |ui| {
                    for (row, pair) in sans.chunks(2).enumerate() {
                        ui.label(RichText::new(format!("{}.", row + 1)).color(MUTED).monospace());
                        for (i, san) in pair.iter().enumerate() {
                            let ply = row * 2 + i + 1;
                            let selected = ply == current;
                            let text = RichText::new(san).monospace().size(14.5);
                            let response = ui.add_sized(vec2(84.0, 20.0), egui::Button::selectable(selected, text));
                            if response.clicked() {
                                self.view_ply = (ply < sans.len()).then_some(ply);
                            }
                            if scroll && ply == sans.len() {
                                response.scroll_to_me(Some(Align::BOTTOM));
                            }
                        }
                        ui.end_row();
                    }
                });
            });
        });
    }

    fn engine_line(&self, ui: &mut Ui, color: Color) {
        let kind = self.settings.player(color);
        let thinking = self.job.as_ref().is_some_and(|j| j.color == color);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), egui::Sense::hover());
            board::piece_icon(ui, Piece { color, role: Role::King }, rect.center(), 26.0);
            ui.label(RichText::new(kind.to_string()).size(15.5).strong().color(Color32::WHITE));
            if thinking {
                ui.add(egui::Spinner::new().size(13.0).color(ACCENT));
            }
            if let Some(info) = &self.info[index(color)] {
                let mut parts = Vec::new();
                if let Some(score) = info.score {
                    parts.push(format_score(color.fold_wb(score, score.negate())));
                }
                if let Some(d) = info.depth {
                    parts.push(format!("prof. {d}"));
                }
                if let Some(it) = info.iterations {
                    parts.push(format!("{} iter.", format_count(it)));
                }
                if info.nodes > 0 && info.elapsed.as_secs_f64() > 0.01 {
                    parts.push(format!("{} nodos/s", format_count((info.nodes as f64 / info.elapsed.as_secs_f64()) as u64)));
                }
                ui.label(RichText::new(parts.join("  ·  ")).color(MUTED).size(13.0));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                captured_pieces(ui, self.game.position_at(self.view_ply.unwrap_or(self.game.ply())), color);
            });
        });
    }

    fn board_area(&mut self, ui: &mut Ui) {
        let avail = ui.available_size();
        let line_h = 34.0;
        let bar_w = if self.settings.show_eval_bar { 22.0 } else { 0.0 };
        let gap = 10.0;
        let size = (avail.y - 2.0 * line_h - 2.0 * gap).min(avail.x - bar_w - gap).max(200.0);
        let total = vec2(size + bar_w + gap, size + 2.0 * line_h + 2.0 * gap);
        let origin = ui.max_rect().center() - total / 2.0;

        let (top, bottom) = if self.settings.flipped { (Color::White, Color::Black) } else { (Color::Black, Color::White) };
        let board_rect = egui::Rect::from_min_size(origin + vec2(bar_w + gap, line_h + gap), Vec2::splat(size));

        let top_rect = egui::Rect::from_min_size(origin + vec2(bar_w + gap, 0.0), vec2(size, line_h));
        ui.scope_builder(egui::UiBuilder::new().max_rect(top_rect), |ui| self.engine_line(ui, top));
        let bottom_rect = egui::Rect::from_min_size(board_rect.left_bottom() + vec2(0.0, gap), vec2(size, line_h));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bottom_rect), |ui| self.engine_line(ui, bottom));

        if self.settings.show_eval_bar {
            let bar = egui::Rect::from_min_size(egui::pos2(origin.x, board_rect.top()), vec2(bar_w, size));
            eval_bar(ui, bar, self.eval, self.settings.flipped);
        }

        // sombra del tablero
        ui.painter().rect_filled(board_rect.translate(vec2(0.0, 6.0)).expand(2.0), CornerRadius::same(6), Color32::from_black_alpha(90));

        let live = self.view_ply.is_none();
        let ply = self.view_ply.unwrap_or(self.game.ply());
        let pos = self.game.position_at(ply).clone();
        let last_move = ply.checked_sub(1).map(|i| self.game.moves()[i]);
        let human = Color::ALL.into_iter().find(|&c| self.settings.player(c) == PlayerKind::Human && c == pos.turn());
        let opts = BoardOptions {
            flipped: self.settings.flipped,
            theme: self.settings.theme,
            show_coordinates: self.settings.show_coordinates,
            show_legal_moves: self.settings.show_legal_moves,
            interactive: if live && !self.game.status().is_over() { human } else { None },
        };
        if let Some(m) = board::show(ui, board_rect, &pos, last_move, &opts, &mut self.board) {
            self.play_move(m, false);
        }

        if !live {
            let label = egui::Rect::from_min_size(board_rect.left_top() + vec2(8.0, 8.0), vec2(170.0, 26.0));
            ui.painter().rect_filled(label, CornerRadius::same(6), Color32::from_black_alpha(170));
            ui.painter().text(label.center(), Align2::CENTER_CENTER, format!("Revisando jugada {ply}"), FontId::proportional(13.5), Color32::WHITE);
        }

        let status = self.game.status();
        if live && status.is_over() && !self.board.is_animating() {
            self.game_over_banner(ui, board_rect, status);
        }
    }

    fn game_over_banner(&mut self, ui: &mut Ui, board_rect: egui::Rect, status: GameStatus) {
        let rect = egui::Rect::from_center_size(board_rect.center(), vec2((board_rect.width() * 0.62).max(260.0), 130.0));
        let painter = ui.painter();
        painter.rect_filled(rect.translate(vec2(0.0, 4.0)), CornerRadius::same(14), Color32::from_black_alpha(120));
        painter.rect_filled(rect, CornerRadius::same(14), Color32::from_rgba_unmultiplied(28, 29, 34, 240));
        painter.rect_stroke(rect, CornerRadius::same(14), Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        let title = match status.winner() {
            Some(c) => format!("Ganan las {}", color_name(c).to_lowercase()),
            None => "Tablas".to_string(),
        };
        painter.text(rect.center_top() + vec2(0.0, 26.0), Align2::CENTER_CENTER, title, FontId::proportional(24.0), Color32::WHITE);
        painter.text(rect.center_top() + vec2(0.0, 54.0), Align2::CENTER_CENTER, status.description(), FontId::proportional(14.0), MUTED);
        let button = egui::Rect::from_center_size(rect.center_bottom() - vec2(0.0, 28.0), vec2(150.0, 32.0));
        if ui.put(button, egui::Button::new(RichText::new("Nueva partida").size(15.0).strong())).clicked() {
            self.new_game();
        }
    }

    fn settings_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("⚙  Opciones", |ui| {
            ui.label(RichText::new("Tablero").color(MUTED));
            for theme in BoardTheme::ALL {
                ui.radio_value(&mut self.settings.theme, theme, theme.name());
            }
            ui.separator();
            ui.checkbox(&mut self.settings.show_coordinates, "Coordenadas");
            ui.checkbox(&mut self.settings.show_legal_moves, "Mostrar jugadas legales");
            ui.checkbox(&mut self.settings.show_eval_bar, "Barra de evaluación");
        });
    }
}

/// Barra vertical de evaluacion (blancas abajo salvo que el tablero este girado).
fn eval_bar(ui: &Ui, rect: egui::Rect, eval: Option<Score>, flipped: bool) {
    let painter = ui.painter();
    let white_share = match eval {
        Some(Score::Cp(cp)) => 0.5 + 0.5 * (cp as f32 / 600.0).tanh(),
        Some(Score::Mate(n)) => {
            if n > 0 {
                1.0
            } else {
                0.0
            }
        }
        None => 0.5,
    };
    painter.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(52, 52, 56));
    let white_h = rect.height() * white_share;
    let white_rect = if flipped {
        egui::Rect::from_min_size(rect.min, vec2(rect.width(), white_h))
    } else {
        egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - white_h), rect.max)
    };
    painter.rect_filled(white_rect, CornerRadius::same(4), Color32::from_rgb(238, 238, 238));
    painter.line_segment([rect.left_center(), rect.right_center()], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 80, 80, 140)));
    if let Some(score) = eval {
        let text = format_score(score);
        let white_ahead = white_share >= 0.5;
        // el texto va en el extremo del bando que va ganando
        let at_bottom = white_ahead != flipped;
        let (pos, align) = if at_bottom {
            (rect.center_bottom() - vec2(0.0, 4.0), Align2::CENTER_BOTTOM)
        } else {
            (rect.center_top() + vec2(0.0, 4.0), Align2::CENTER_TOP)
        };
        let color = if white_ahead { Color32::from_rgb(40, 40, 44) } else { Color32::from_rgb(230, 230, 230) };
        let short = text.trim_start_matches('+');
        painter.text(pos, align, short, FontId::proportional(10.0), color);
    }
}

/// Piezas que ha capturado `color` y ventaja de material.
fn captured_pieces(ui: &mut Ui, pos: &shakmaty::Chess, color: Color) {
    const START: [(Role, i32); 5] = [(Role::Pawn, 8), (Role::Knight, 2), (Role::Bishop, 2), (Role::Rook, 2), (Role::Queen, 1)];
    let board = pos.board();
    let value = |role: Role| match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    };
    let material = |c: Color| START.iter().map(|&(r, _)| (board.by_piece(Piece { color: c, role: r }).count() as i32) * value(r)).sum::<i32>();
    let advantage = material(color) - material(!color);

    // en right_to_left lo primero queda a la derecha
    if advantage > 0 {
        ui.label(RichText::new(format!("+{advantage}")).color(MUTED).strong());
    }
    let size = 20.0;
    for &(role, count) in START.iter().rev() {
        let missing = (count - board.by_piece(Piece { color: !color, role }).count() as i32).max(0);
        for _ in 0..missing {
            let (rect, _) = ui.allocate_exact_size(vec2(size * 0.62, size), egui::Sense::hover());
            board::piece_icon(ui, Piece { color: !color, role }, rect.center(), size);
        }
    }
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.5));
        style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        let v = &mut style.visuals;
        v.panel_fill = PANEL_BG;
        v.window_fill = CARD_BG;
        v.extreme_bg_color = Color32::from_rgb(24, 25, 29);
        v.faint_bg_color = Color32::from_rgb(48, 50, 57);
        v.selection.bg_fill = Color32::from_rgb(120, 92, 30);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.slider_trailing_fill = true;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(7);
        }
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(54, 56, 64);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(68, 71, 80);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(84, 88, 98);
    });
}

impl eframe::App for ChessApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_engine();
        self.handle_keys(ctx);
        self.maybe_start_engine(ctx);
        if self.job.is_some() {
            // refresca el cronometro de "pensando"
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        egui::SidePanel::right("panel")
            .exact_width(360.0)
            .resizable(false)
            .frame(Frame::new().fill(PANEL_BG).inner_margin(Margin::same(14)))
            .show(ctx, |ui| self.side_panel(ui));

        egui::CentralPanel::default()
            .frame(Frame::new().fill(APP_BG).inner_margin(Margin::same(18)))
            .show(ctx, |ui| {
                let menu_rect = egui::Rect::from_min_size(ui.max_rect().min, vec2(140.0, 26.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(menu_rect), |ui| self.settings_menu(ui));
                self.board_area(ui);
            });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }
}
