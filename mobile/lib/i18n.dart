// Interface texts in English and Spanish, like the desktop app (src/ui/i18n.rs).

import 'dart:ui';

import 'src/rust/api/chess.dart';

enum Language { english, spanish }

Language systemLanguage() =>
    PlatformDispatcher.instance.locale.languageCode == 'es' ? Language.spanish : Language.english;

class Tr {
  const Tr(this.language);

  final Language language;

  bool get _es => language == Language.spanish;

  String get appTitle => _es ? 'Ajedrez' : 'Chess';
  String get newGame => _es ? 'Nueva partida' : 'New game';
  String get play => _es ? 'Jugar' : 'Play';
  String get yourColor => _es ? 'Juegas con' : 'You play';
  String get white => _es ? 'Blancas' : 'White';
  String get black => _es ? 'Negras' : 'Black';
  String get random => _es ? 'Al azar' : 'Random';
  String get opponent => _es ? 'Rival' : 'Opponent';
  String get level => _es ? 'Nivel' : 'Level';
  String get timePerMove => _es ? 'Tiempo por jugada' : 'Time per move';
  String get undo => _es ? 'Deshacer' : 'Undo';
  String get hint => _es ? 'Pista' : 'Hint';
  String get flip => _es ? 'Girar tablero' : 'Flip board';
  String get thinking => _es ? 'Pensando…' : 'Thinking…';
  String get yourTurn => _es ? 'Te toca' : 'Your move';
  String get promoteTo => _es ? 'Coronar a' : 'Promote to';
  String get moves => _es ? 'Jugadas' : 'Moves';
  String get vsComputer => _es ? 'Contra la computadora' : 'Against the computer';
  String get vsComputerHint =>
      _es ? 'MiniMax, MCTS y más, con 10 niveles' : 'MiniMax, MCTS and more, with 10 levels';
  String get twoPlayers => _es ? 'Dos jugadores' : 'Two players';
  String get twoPlayersHint => _es ? 'Por turnos en el mismo teléfono' : 'Take turns on the same phone';
  String get autoFlip => _es ? 'Girar el tablero en cada turno' : 'Turn the board every move';
  String get you => _es ? 'Tú' : 'You';
  String get whiteToMove => _es ? 'Mueven las blancas' : 'White to move';
  String get blackToMove => _es ? 'Mueven las negras' : 'Black to move';
  String get check => _es ? 'Jaque' : 'Check';
  String get gameOver => _es ? 'Fin de la partida' : 'Game over';
  String get settings => _es ? 'Opciones' : 'Settings';
  String get subtitle => _es ? 'Motores de ajedrez escritos en Rust' : 'Chess engines written in Rust';
  String get youWin => _es ? '¡Ganaste!' : 'You won!';
  String get youLose => _es ? 'Perdiste' : 'You lost';
  String get draw => _es ? 'Tablas' : 'Draw';
  String get whiteWins => _es ? 'Ganan las blancas' : 'White wins';
  String get blackWins => _es ? 'Ganan las negras' : 'Black wins';
  String get close => _es ? 'Cerrar' : 'Close';
  String get languageLabel => _es ? 'Idioma' : 'Language';

  String seconds(double s) => '${s % 1 == 0 ? s.toStringAsFixed(0) : s.toStringAsFixed(1)} s';

  String engineName(EngineKind kind) => switch (kind) {
    EngineKind.random => _es ? 'Aleatorio' : 'Random',
    EngineKind.greedy => _es ? 'Voraz' : 'Greedy',
    EngineKind.miniMax => 'MiniMax',
    EngineKind.mcts => 'MCTS',
  };

  String outcome(Outcome outcome) => switch (outcome) {
    Outcome.ongoing => '',
    Outcome.whiteWins => _es ? 'Jaque mate, ganan las blancas' : 'Checkmate, White wins',
    Outcome.blackWins => _es ? 'Jaque mate, ganan las negras' : 'Checkmate, Black wins',
    Outcome.stalemate => _es ? 'Tablas por ahogado' : 'Draw by stalemate',
    Outcome.insufficientMaterial =>
      _es ? 'Tablas por material insuficiente' : 'Draw by insufficient material',
    Outcome.fiftyMoves => _es ? 'Tablas por la regla de 50 jugadas' : 'Draw by the 50-move rule',
    Outcome.repetition => _es ? 'Tablas por triple repetición' : 'Draw by threefold repetition',
  };

  String languageName(Language l) => switch (l) {
    Language.english => 'English',
    Language.spanish => 'Español',
  };
}
