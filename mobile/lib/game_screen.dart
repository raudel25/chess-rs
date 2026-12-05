// A game against an engine or between two people on the same phone.

import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_svg/flutter_svg.dart';

import 'board.dart';
import 'i18n.dart';
import 'settings.dart';
import 'src/rust/api/chess.dart';

/// Thinking time of the hint engine, as on the desktop.
const _hintMillis = 1500;

class GameScreen extends StatefulWidget {
  const GameScreen({super.key, required this.settings});

  final Settings settings;

  @override
  State<GameScreen> createState() => _GameScreenState();
}

class _GameScreenState extends State<GameScreen> {
  /// `null` in two-player mode.
  ChessEngine? _engine;
  late final bool _humanWhite;

  /// Orientation chosen by the user; with auto-flip it is combined with the side to move.
  late bool _flipped;
  ChessGame _game = ChessGame();
  bool _thinking = false;
  bool _resultShown = false;

  /// Full-strength engine for hints, independent of the opponent; created on first use.
  ChessEngine? _hintEngine;
  bool _hintBusy = false;

  /// Suggested move (origin, destination) and the position it is for.
  List<int>? _hint;
  String? _hintFen;

  /// Increases whenever a pending engine answer must be ignored (undo, new game, leaving the screen).
  int _generation = 0;

  // cached view of the position, refreshed after every change
  late List<BoardPiece> _pieces;
  late List<LegalMove> _legal;
  late List<String> _sans;
  late Outcome _outcome;

  Settings get s => widget.settings;
  Tr get tr => s.tr;
  bool get _twoPlayers => s.mode == GameMode.twoPlayers;
  bool get _humanToMove => _twoPlayers || _game.whiteToMove() == _humanWhite;
  bool get _boardFlipped => (_twoPlayers && s.autoFlip && !_game.whiteToMove()) != _flipped;

  @override
  void initState() {
    super.initState();
    if (!_twoPlayers) _engine = ChessEngine(kind: s.engine, level: s.level);
    _humanWhite = switch (s.humanColor) {
      _ when _twoPlayers => true,
      HumanColor.white => true,
      HumanColor.black => false,
      HumanColor.random => Random().nextBool(),
    };
    _flipped = !_humanWhite;
    _refresh();
    _maybeEngineMove();
  }

  @override
  void dispose() {
    _generation++;
    _engine?.stop();
    _hintEngine?.stop();
    super.dispose();
  }

  void _refresh() {
    _pieces = _game.pieces();
    _outcome = _game.outcome();
    _legal = _outcome == Outcome.ongoing && _humanToMove && !_thinking ? _game.legalMoves() : const [];
    _sans = _game.sans();
    if (_hint != null && _hintFen != _game.fen()) _hint = null;
  }

  void _afterMove() {
    HapticFeedback.selectionClick();
    setState(_refresh);
    if (_outcome != Outcome.ongoing && !_resultShown) {
      _resultShown = true;
      Future.delayed(const Duration(milliseconds: 450), () {
        if (mounted) _showResult();
      });
    }
  }

  void _onHumanMove(String uci) {
    _hintEngine?.stop();
    _game.play(uci: uci);
    _afterMove();
    _maybeEngineMove();
  }

  Future<void> _maybeEngineMove() async {
    final engine = _engine;
    if (engine == null || _humanToMove || _game.outcome() != Outcome.ongoing) return;
    final generation = ++_generation;
    setState(() {
      _thinking = true;
      _refresh();
    });
    final millis = (s.secondsPerMove * 1000).round();
    final uci = await engine.choose(game: _game.copy(), millis: millis);
    if (!mounted || generation != _generation) return;
    _thinking = false;
    if (uci != null) _game.play(uci: uci);
    _afterMove();
  }

  bool get _canHint => _outcome == Outcome.ongoing && _humanToMove && !_thinking && !_hintBusy;

  Future<void> _requestHint() async {
    final engine = _hintEngine ??= ChessEngine(kind: EngineKind.miniMax, level: maxLevel());
    final fen = _game.fen();
    setState(() => _hintBusy = true);
    final uci = await engine.choose(game: _game.copy(), millis: _hintMillis);
    if (!mounted) return;
    setState(() {
      _hintBusy = false;
      // the position may have changed while thinking (a move, undo or a new game)
      if (uci == null || fen != _game.fen()) return;
      for (final m in _game.legalMoves()) {
        if (m.uci == uci) {
          _hint = [m.from, m.to];
          _hintFen = fen;
        }
      }
    });
  }

  bool get _canUndo => _twoPlayers ? _game.ply() > 0 : _game.ply() > (_humanWhite ? 0 : 1);

  /// Takes back one move with two players; against an engine, the user's last move and the answer.
  void _undo() {
    _hintEngine?.stop();
    if (_thinking) {
      _generation++;
      _engine?.stop();
      _thinking = false;
    }
    _game.undo();
    if (!_humanToMove) _game.undo();
    _engine?.reset();
    _resultShown = false;
    setState(_refresh);
    _maybeEngineMove();
  }

  void _newGame() {
    _generation++;
    _hintEngine?.stop();
    _engine?.stop();
    _engine?.reset();
    setState(() {
      _thinking = false;
      _resultShown = false;
      _game = ChessGame();
      _refresh();
    });
    _maybeEngineMove();
  }

  String _playerName(bool white) {
    if (_twoPlayers) return white ? tr.white : tr.black;
    if (white == _humanWhite) return tr.you;
    final hasLevels = s.engine == EngineKind.miniMax || s.engine == EngineKind.mcts;
    return hasLevels ? '${tr.engineName(s.engine)} · ${tr.level} ${s.level}' : tr.engineName(s.engine);
  }

  /// Text under the name of the side to move.
  String? _activeNote(bool white) {
    if (_outcome != Outcome.ongoing || _game.whiteToMove() != white) return null;
    if (_thinking) return tr.thinking;
    if (_game.checkedKing() != null) return tr.check;
    return _twoPlayers || white == _humanWhite ? tr.yourTurn : null;
  }

  Future<void> _showResult() => showDialog<void>(
    context: context,
    builder: (context) {
      final theme = Theme.of(context);
      final winner = switch (_outcome) {
        Outcome.whiteWins => true,
        Outcome.blackWins => false,
        _ => null,
      };
      final String headline;
      final IconData icon;
      if (winner == null) {
        headline = tr.draw;
        icon = Icons.handshake_outlined;
      } else if (_twoPlayers) {
        headline = winner ? tr.whiteWins : tr.blackWins;
        icon = Icons.emoji_events_outlined;
      } else if (winner == _humanWhite) {
        headline = tr.youWin;
        icon = Icons.emoji_events_outlined;
      } else {
        headline = tr.youLose;
        icon = Icons.sentiment_dissatisfied_outlined;
      }
      return AlertDialog(
        icon: Icon(icon, size: 48, color: theme.colorScheme.primary),
        title: Text(headline, style: const TextStyle(fontWeight: FontWeight.w800)),
        content: Text(tr.outcome(_outcome), textAlign: TextAlign.center),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context), child: Text(tr.close)),
          FilledButton(
            onPressed: () {
              Navigator.pop(context);
              _newGame();
            },
            child: Text(tr.newGame),
          ),
        ],
      );
    },
  );

  @override
  Widget build(BuildContext context) {
    final flipped = _boardFlipped;
    final board = Container(
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(6),
        boxShadow: const [BoxShadow(color: Color(0x55000000), blurRadius: 18, offset: Offset(0, 8))],
      ),
      child: ClipRRect(
        borderRadius: BorderRadius.circular(6),
        child: ChessBoard(
          pieces: _pieces,
          legalMoves: _legal,
          flipped: flipped,
          ply: _game.ply(),
          lastMove: _game.lastMove(),
          checkedKing: _game.checkedKing(),
          hint: _hint,
          onMove: _onHumanMove,
          tr: tr,
        ),
      ),
    );
    // the side at the bottom of the board
    final bottomWhite = !flipped;
    Widget bar(bool white) => _PlayerBar(
      white: white,
      name: _playerName(white),
      note: _activeNote(white),
      active: _outcome == Outcome.ongoing && _game.whiteToMove() == white,
      thinking: _thinking && _game.whiteToMove() == white,
      pieces: _pieces,
    );
    final moves = _MoveStrip(sans: _sans);

    return Scaffold(
      appBar: AppBar(
        title: Text(_twoPlayers ? tr.twoPlayers : tr.vsComputer),
        backgroundColor: Colors.transparent,
      ),
      body: SafeArea(
        child: OrientationBuilder(
          builder: (context, orientation) {
            if (orientation == Orientation.landscape) {
              return Row(
                children: [
                  Padding(padding: const EdgeInsets.all(12), child: board),
                  Expanded(
                    child: Column(
                      children: [
                        bar(!bottomWhite),
                        const SizedBox(height: 8),
                        moves,
                        const Spacer(),
                        bar(bottomWhite),
                        _actions(),
                      ],
                    ),
                  ),
                ],
              );
            }
            return Column(
              children: [
                moves,
                const Spacer(),
                bar(!bottomWhite),
                Padding(padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 8), child: board),
                bar(bottomWhite),
                const Spacer(),
                _actions(),
              ],
            );
          },
        ),
      ),
    );
  }

  Widget _actions() => Padding(
    padding: const EdgeInsets.fromLTRB(12, 4, 12, 8),
    child: Row(
      children: [
        _ActionButton(icon: Icons.add_circle_outline, label: tr.newGame, onPressed: _newGame),
        _ActionButton(
          icon: Icons.swap_vert_rounded,
          label: tr.flip,
          onPressed: () => setState(() => _flipped = !_flipped),
        ),
        _ActionButton(
          icon: _hintBusy ? Icons.hourglass_top_rounded : Icons.lightbulb_outline_rounded,
          label: tr.hint,
          onPressed: _canHint ? _requestHint : null,
        ),
        _ActionButton(icon: Icons.undo_rounded, label: tr.undo, onPressed: _canUndo ? _undo : null),
      ],
    ),
  );
}

class _ActionButton extends StatelessWidget {
  const _ActionButton({required this.icon, required this.label, required this.onPressed});

  final IconData icon;
  final String label;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final color = onPressed == null ? scheme.onSurface.withValues(alpha: 0.35) : scheme.onSurface;
    return Expanded(
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: onPressed,
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, color: color, size: 26),
              const SizedBox(height: 4),
              Text(
                label,
                style: TextStyle(fontSize: 12, color: color),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

const _startCount = {
  PieceRole.pawn: 8,
  PieceRole.knight: 2,
  PieceRole.bishop: 2,
  PieceRole.rook: 2,
  PieceRole.queen: 1,
};
const _value = {
  PieceRole.pawn: 1,
  PieceRole.knight: 3,
  PieceRole.bishop: 3,
  PieceRole.rook: 5,
  PieceRole.queen: 9,
};

int _material(List<BoardPiece> pieces, bool white) =>
    pieces.where((p) => p.white == white).fold(0, (sum, p) => sum + (_value[p.role] ?? 0));

/// Pieces of the other colour missing from the board, most valuable first.
List<PieceRole> _captured(List<BoardPiece> pieces, bool byWhite) {
  final result = <PieceRole>[];
  for (final role in [PieceRole.queen, PieceRole.rook, PieceRole.bishop, PieceRole.knight, PieceRole.pawn]) {
    final left = pieces.where((p) => p.white != byWhite && p.role == role).length;
    for (var i = left; i < _startCount[role]!; i++) {
      result.add(role);
    }
  }
  return result;
}

/// Name, captured pieces and material advantage of one side; highlighted when it is its turn.
class _PlayerBar extends StatelessWidget {
  const _PlayerBar({
    required this.white,
    required this.name,
    required this.note,
    required this.active,
    required this.thinking,
    required this.pieces,
  });

  final bool white;
  final String name;
  final String? note;
  final bool active;
  final bool thinking;
  final List<BoardPiece> pieces;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final captured = _captured(pieces, white);
    final advantage = _material(pieces, white) - _material(pieces, !white);
    return AnimatedContainer(
      duration: const Duration(milliseconds: 250),
      margin: const EdgeInsets.symmetric(horizontal: 6),
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
      decoration: BoxDecoration(
        color: active ? scheme.primaryContainer : scheme.surfaceContainerLow,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: active ? scheme.primary : Colors.transparent, width: 1.5),
      ),
      child: Row(
        children: [
          Container(
            width: 40,
            height: 40,
            padding: const EdgeInsets.all(4),
            decoration: BoxDecoration(
              color: white ? const Color(0xfff4f1ea) : const Color(0xffcfc8bc),
              borderRadius: BorderRadius.circular(10),
            ),
            child: SvgPicture.asset(pieceAsset(white, PieceRole.king)),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        name,
                        style: theme.textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                    if (note != null) ...[
                      const SizedBox(width: 8),
                      if (thinking) ...[
                        const SizedBox(
                          width: 12,
                          height: 12,
                          child: CircularProgressIndicator(strokeWidth: 2),
                        ),
                        const SizedBox(width: 6),
                      ],
                      Text(note!, style: theme.textTheme.bodySmall?.copyWith(color: scheme.primary)),
                    ],
                  ],
                ),
                const SizedBox(height: 2),
                SizedBox(
                  height: 18,
                  child: Row(
                    children: [
                      for (final role in captured)
                        Align(
                          widthFactor: 0.6,
                          child: SvgPicture.asset(pieceAsset(!white, role), width: 18, height: 18),
                        ),
                      if (advantage > 0) ...[
                        const SizedBox(width: 6),
                        Text(
                          '+$advantage',
                          style: theme.textTheme.labelSmall?.copyWith(fontWeight: FontWeight.w700),
                        ),
                      ],
                    ],
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// Moves in SAN on one scrolling line, following the last one.
class _MoveStrip extends StatefulWidget {
  const _MoveStrip({required this.sans});

  final List<String> sans;

  @override
  State<_MoveStrip> createState() => _MoveStripState();
}

class _MoveStripState extends State<_MoveStrip> {
  final _scroll = ScrollController();

  @override
  void didUpdateWidget(_MoveStrip old) {
    super.didUpdateWidget(old);
    if (widget.sans.length != old.sans.length) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_scroll.hasClients) {
          _scroll.animateTo(
            _scroll.position.maxScrollExtent,
            duration: const Duration(milliseconds: 250),
            curve: Curves.easeOut,
          );
        }
      });
    }
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sans = widget.sans;
    return SizedBox(
      height: 40,
      child: ListView.builder(
        controller: _scroll,
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.symmetric(horizontal: 12),
        itemCount: sans.length,
        itemBuilder: (context, i) {
          final last = i == sans.length - 1;
          return Padding(
            padding: const EdgeInsets.symmetric(horizontal: 2, vertical: 6),
            child: Row(
              children: [
                if (i.isEven)
                  Padding(
                    padding: const EdgeInsets.only(left: 6, right: 2),
                    child: Text(
                      '${i ~/ 2 + 1}.',
                      style: theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant),
                    ),
                  ),
                Container(
                  padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                  decoration: BoxDecoration(
                    color: last ? theme.colorScheme.primary : Colors.transparent,
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Text(
                    sans[i],
                    style: theme.textTheme.bodyMedium?.copyWith(
                      fontWeight: FontWeight.w600,
                      color: last ? theme.colorScheme.onPrimary : null,
                    ),
                  ),
                ),
              ],
            ),
          );
        },
      ),
    );
  }
}
