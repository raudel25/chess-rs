// Game settings, saved between sessions.

import 'package:shared_preferences/shared_preferences.dart';

import 'i18n.dart';
import 'src/rust/api/chess.dart';

enum HumanColor { white, black, random }

enum GameMode { engine, twoPlayers }

class Settings {
  GameMode mode = GameMode.engine;

  /// In two-player mode, turn the board towards the side to move.
  bool autoFlip = false;
  HumanColor humanColor = HumanColor.white;
  EngineKind engine = EngineKind.miniMax;
  int level = 5;
  double secondsPerMove = 1.0;
  Language language = systemLanguage();

  Tr get tr => Tr(language);

  static Future<Settings> load() async {
    final s = Settings();
    final p = await SharedPreferences.getInstance();
    s.mode = _byName(GameMode.values, p.getString('mode')) ?? s.mode;
    s.autoFlip = p.getBool('autoFlip') ?? s.autoFlip;
    s.humanColor = _byName(HumanColor.values, p.getString('humanColor')) ?? s.humanColor;
    s.engine = _byName(EngineKind.values, p.getString('engine')) ?? s.engine;
    s.level = p.getInt('level') ?? s.level;
    s.secondsPerMove = p.getDouble('secondsPerMove') ?? s.secondsPerMove;
    s.language = _byName(Language.values, p.getString('language')) ?? s.language;
    return s;
  }

  Future<void> save() async {
    final p = await SharedPreferences.getInstance();
    await p.setString('mode', mode.name);
    await p.setBool('autoFlip', autoFlip);
    await p.setString('humanColor', humanColor.name);
    await p.setString('engine', engine.name);
    await p.setInt('level', level);
    await p.setDouble('secondsPerMove', secondsPerMove);
    await p.setString('language', language.name);
  }
}

T? _byName<T extends Enum>(List<T> values, String? name) {
  for (final v in values) {
    if (v.name == name) return v;
  }
  return null;
}
