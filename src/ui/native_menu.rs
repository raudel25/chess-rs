//! Native macOS menu bar (muda). On other systems the menus live inside the window.
//!
//! The menu items are rebuilt when the language changes; check marks are synced with the
//! settings every frame. Clicks arrive through a channel as [`MenuAction`]s.

use std::sync::mpsc::{Receiver, channel};

use eframe::egui;
use muda::accelerator::Accelerator;
use muda::{AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use super::board::BoardTheme;
use super::i18n::{Language, Tr};

/// Something the user asked for from the menu bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    NewGame,
    Start,
    Undo,
    Hint,
    TogglePause,
    Flip,
    CopyFen,
    CopyPgn,
    SavePgn,
    Load,
    Quit,
    Language(Language),
    Theme(BoardTheme),
    ToggleCoordinates,
    ToggleLegalMoves,
    ToggleEvalBar,
    ToggleEngineArrow,
    ReviewGame,
    TogglePuzzles,
    ToggleAnalysis,
    ToggleSound,
}

impl MenuAction {
    /// Every action with its menu id (the id is the action's position in this list).
    fn all() -> Vec<MenuAction> {
        let mut all = vec![
            MenuAction::NewGame,
            MenuAction::Start,
            MenuAction::Undo,
            MenuAction::Hint,
            MenuAction::TogglePause,
            MenuAction::Flip,
            MenuAction::CopyFen,
            MenuAction::CopyPgn,
            MenuAction::SavePgn,
            MenuAction::Load,
            MenuAction::Quit,
            MenuAction::ToggleCoordinates,
            MenuAction::ToggleLegalMoves,
            MenuAction::ToggleEvalBar,
            MenuAction::ToggleEngineArrow,
            MenuAction::ReviewGame,
            MenuAction::TogglePuzzles,
            MenuAction::ToggleAnalysis,
            MenuAction::ToggleSound,
        ];
        all.extend(Language::ALL.map(MenuAction::Language));
        all.extend(BoardTheme::ALL.map(MenuAction::Theme));
        all
    }

    fn id(self) -> String {
        let index = Self::all().iter().position(|&a| a == self).expect("every action is listed");
        format!("action-{index}")
    }

    fn from_id(id: &str) -> Option<MenuAction> {
        let index: usize = id.strip_prefix("action-")?.parse().ok()?;
        Self::all().get(index).copied()
    }
}

/// Settings shown as check marks in the menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MenuState {
    pub language: Language,
    pub theme: BoardTheme,
    pub coordinates: bool,
    pub legal_moves: bool,
    pub eval_bar: bool,
    pub engine_arrow: bool,
    pub analysis: bool,
    pub sound: bool,
    pub puzzles: bool,
}

impl MenuState {
    fn is_checked(self, action: MenuAction) -> bool {
        match action {
            MenuAction::Language(language) => self.language == language,
            MenuAction::Theme(theme) => self.theme == theme,
            MenuAction::ToggleCoordinates => self.coordinates,
            MenuAction::ToggleLegalMoves => self.legal_moves,
            MenuAction::ToggleEvalBar => self.eval_bar,
            MenuAction::ToggleEngineArrow => self.engine_arrow,
            MenuAction::ToggleAnalysis => self.analysis,
            MenuAction::ToggleSound => self.sound,
            MenuAction::TogglePuzzles => self.puzzles,
            _ => false,
        }
    }
}

pub struct NativeMenu {
    /// The menu must stay alive while it is installed.
    _menu: Menu,
    checks: Vec<(MenuAction, CheckMenuItem)>,
    state: MenuState,
    events: Receiver<MenuAction>,
}

fn accelerator(text: &str) -> Option<Accelerator> {
    text.parse().ok()
}

impl NativeMenu {
    /// Installs the menu bar. Menu clicks wake the interface up through `ctx`.
    pub fn install(ctx: &egui::Context, state: MenuState) -> NativeMenu {
        let (tx, events) = channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some(action) = MenuAction::from_id(event.id.as_ref()) {
                let _ = tx.send(action);
                ctx.request_repaint();
            }
        }));
        let (menu, checks) = build(state);
        NativeMenu { _menu: menu, checks, state, events }
    }

    /// Actions requested since the last call.
    pub fn actions(&self) -> Vec<MenuAction> {
        self.events.try_iter().collect()
    }

    /// Updates the check marks (and rebuilds the texts if the language changed).
    pub fn sync(&mut self, state: MenuState) {
        if state == self.state {
            return;
        }
        if state.language != self.state.language {
            let (menu, checks) = build(state);
            self._menu = menu;
            self.checks = checks;
        } else {
            for (action, item) in &self.checks {
                item.set_checked(state.is_checked(*action));
            }
        }
        self.state = state;
    }
}

/// Builds the menu bar and installs it as the application menu.
fn build(state: MenuState) -> (Menu, Vec<(MenuAction, CheckMenuItem)>) {
    let tr = Tr(state.language);
    let item = |action: MenuAction, text: &str, shortcut: &str| MenuItem::with_id(action.id(), text, true, accelerator(shortcut));
    let mut checks = Vec::new();
    let mut check = |action: MenuAction, text: &str| {
        let item = CheckMenuItem::with_id(action.id(), text, true, state.is_checked(action), None);
        checks.push((action, item.clone()));
        item
    };

    let about = AboutMetadata {
        name: Some(tr.app_title().to_string()),
        version: Some(env!("CARGO_PKG_VERSION").to_string()),
        comments: Some(tr.menu_comments().to_string()),
        website: Some("https://github.com/raudel25/chess-rs".to_string()),
        ..Default::default()
    };
    let app_menu = Submenu::with_items(
        tr.app_title(),
        true,
        &[
            &PredefinedMenuItem::about(Some(&tr.menu_about()), Some(about)),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::services(Some(tr.menu_services())),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some(&tr.menu_hide())),
            &PredefinedMenuItem::hide_others(Some(tr.menu_hide_others())),
            &PredefinedMenuItem::show_all(Some(tr.menu_show_all())),
            &PredefinedMenuItem::separator(),
            // our own Quit (not the predefined one) so eframe gets to save the settings
            &item(MenuAction::Quit, &tr.menu_quit(), "CmdOrCtrl+Q"),
        ],
    )
    .expect("valid app menu");

    let game_menu = Submenu::with_items(
        tr.menu_game(),
        true,
        &[
            &item(MenuAction::NewGame, tr.new_game(), "CmdOrCtrl+N"),
            &item(MenuAction::Start, tr.menu_start(), "CmdOrCtrl+Enter"),
            &item(MenuAction::Undo, tr.menu_undo(), "CmdOrCtrl+Z"),
            &item(MenuAction::Hint, tr.menu_hint(), ""),
            &item(MenuAction::TogglePause, tr.menu_pause(), "CmdOrCtrl+P"),
            &item(MenuAction::ReviewGame, tr.menu_review(), "CmdOrCtrl+R"),
            &PredefinedMenuItem::separator(),
            &check(MenuAction::TogglePuzzles, tr.menu_puzzles()),
            &PredefinedMenuItem::separator(),
            &item(MenuAction::Flip, tr.menu_flip(), ""),
            &PredefinedMenuItem::separator(),
            &item(MenuAction::CopyFen, tr.copy_fen(), ""),
            &item(MenuAction::CopyPgn, tr.copy_pgn(), "CmdOrCtrl+Shift+C"),
            &item(MenuAction::SavePgn, tr.save_pgn(), "CmdOrCtrl+S"),
            &item(MenuAction::Load, tr.load_menu(), "CmdOrCtrl+O"),
        ],
    )
    .expect("valid game menu");

    let language_menu = Submenu::with_items(tr.language(), true, &[]).expect("valid language menu");
    for language in Language::ALL {
        language_menu.append(&check(MenuAction::Language(language), language.native_name())).expect("valid item");
    }
    let theme_menu = Submenu::with_items(tr.menu_theme(), true, &[]).expect("valid theme menu");
    for theme in BoardTheme::ALL {
        theme_menu.append(&check(MenuAction::Theme(theme), tr.theme(theme))).expect("valid item");
    }
    let view_menu = Submenu::with_items(
        tr.menu_view(),
        true,
        &[
            &language_menu,
            &theme_menu,
            &PredefinedMenuItem::separator(),
            &check(MenuAction::ToggleCoordinates, tr.coordinates()),
            &check(MenuAction::ToggleLegalMoves, tr.show_legal_moves()),
            &check(MenuAction::ToggleEvalBar, tr.eval_bar()),
            &check(MenuAction::ToggleEngineArrow, tr.engine_arrow()),
            &check(MenuAction::ToggleAnalysis, tr.live_analysis()),
            &check(MenuAction::ToggleSound, tr.sounds()),
        ],
    )
    .expect("valid view menu");

    let window_menu = Submenu::with_items(
        tr.menu_window(),
        true,
        &[&PredefinedMenuItem::minimize(Some(tr.menu_minimize())), &PredefinedMenuItem::fullscreen(Some(tr.menu_fullscreen()))],
    )
    .expect("valid window menu");

    let menu = Menu::with_items(&[&app_menu, &game_menu, &view_menu, &window_menu]).expect("valid menu bar");
    menu.init_for_nsapp();
    window_menu.set_as_windows_menu_for_nsapp();
    (menu, checks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_ids_round_trip() {
        for action in MenuAction::all() {
            assert_eq!(MenuAction::from_id(&action.id()), Some(action));
        }
        assert_eq!(MenuAction::from_id("other"), None);
    }
}
