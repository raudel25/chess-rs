// Board drawing and interaction: tap a piece and then its destination, or drag it.

import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';

import 'i18n.dart';
import 'src/rust/api/chess.dart';

const _light = Color(0xfff0d9b5);
const _dark = Color(0xffb58863);
const _selectedColor = Color(0x8014551e);
const _lastMoveColor = Color(0x66cdd26a);
const _dot = Color(0x47000000);
const _hintColor = Color(0xc8289646);

String pieceAsset(bool white, PieceRole role) {
  final letter = switch (role) {
    PieceRole.pawn => 'p',
    PieceRole.knight => 'n',
    PieceRole.bishop => 'b',
    PieceRole.rook => 'r',
    PieceRole.queen => 'q',
    PieceRole.king => 'k',
  };
  return 'assets/pieces/Chess_$letter${white ? 'l' : 'd'}t45.svg';
}

class ChessBoard extends StatefulWidget {
  const ChessBoard({
    super.key,
    required this.pieces,
    required this.legalMoves,
    required this.flipped,
    required this.onMove,
    required this.tr,
    required this.ply,
    this.lastMove,
    this.checkedKing,
    this.hint,
  });

  final List<BoardPiece> pieces;

  /// Half-moves played: when it grows by one, the last move is animated.
  final int ply;

  /// Moves the user may play now (empty while the engine thinks or the game is over).
  final List<LegalMove> legalMoves;
  final bool flipped;
  final Uint8List? lastMove;
  final int? checkedKing;

  /// Suggested move (origin, destination), drawn as an arrow.
  final List<int>? hint;
  final void Function(String uci) onMove;
  final Tr tr;

  @override
  State<ChessBoard> createState() => _ChessBoardState();
}

class _ChessBoardState extends State<ChessBoard> {
  int? _selected;
  int? _dragFrom;
  Offset? _dragPos;

  /// Move being animated (origin, destination) and a key that restarts the animation.
  int? _animFrom, _animTo;
  int _animKey = 0;

  /// The user dropped the piece on its square: that move is not animated.
  bool _dropped = false;

  @override
  void didUpdateWidget(ChessBoard old) {
    super.didUpdateWidget(old);
    // a new position invalidates the selection
    if (!identical(old.pieces, widget.pieces)) {
      _selected = null;
      _dragFrom = null;
    }
    final last = widget.lastMove;
    if (widget.ply == old.ply + 1 && last != null && !_dropped) {
      _animFrom = last[0];
      _animTo = last[1];
      _animKey++;
    } else if (widget.ply != old.ply) {
      _animFrom = _animTo = null;
    }
    if (widget.ply != old.ply) _dropped = false;
    if (widget.flipped != old.flipped) _animFrom = _animTo = null;
  }

  /// Top-left corner of a square, in board coordinates.
  Offset _origin(int sq, double size) {
    final file = sq % 8, rank = sq ~/ 8;
    final col = widget.flipped ? 7 - file : file;
    final row = widget.flipped ? rank : 7 - rank;
    return Offset(col * size, row * size);
  }

  int? _squareAt(Offset p, double size) {
    final col = (p.dx / size).floor(), row = (p.dy / size).floor();
    if (col < 0 || col > 7 || row < 0 || row > 7) return null;
    final file = widget.flipped ? 7 - col : col;
    final rank = widget.flipped ? row : 7 - row;
    return rank * 8 + file;
  }

  bool _canMoveFrom(int sq) => widget.legalMoves.any((m) => m.from == sq);

  Set<int> _targets(int? from) => from == null
      ? {}
      : {
          for (final m in widget.legalMoves)
            if (m.from == from) m.to,
        };

  BoardPiece? _pieceOn(int sq) {
    for (final p in widget.pieces) {
      if (p.square == sq) return p;
    }
    return null;
  }

  /// Tries the move from → to; returns whether it was legal.
  Future<bool> _tryMove(int from, int to) async {
    final candidates = widget.legalMoves.where((m) => m.from == from && m.to == to).toList();
    if (candidates.isEmpty) return false;
    var move = candidates.first;
    if (candidates.length > 1) {
      final white = _pieceOn(from)?.white ?? true;
      final role = await _askPromotion(white);
      if (role == null) return true;
      move = candidates.firstWhere((m) => m.promotion == role, orElse: () => candidates.first);
    }
    widget.onMove(move.uci);
    return true;
  }

  Future<PieceRole?> _askPromotion(bool white) => showDialog<PieceRole>(
    context: context,
    builder: (context) => SimpleDialog(
      title: Text(widget.tr.promoteTo),
      children: [
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceEvenly,
          children: [
            for (final role in [PieceRole.queen, PieceRole.rook, PieceRole.bishop, PieceRole.knight])
              IconButton(
                iconSize: 56,
                onPressed: () => Navigator.pop(context, role),
                icon: SvgPicture.asset(pieceAsset(white, role), width: 56, height: 56),
              ),
          ],
        ),
      ],
    ),
  );

  void _onTap(Offset p, double size) async {
    final sq = _squareAt(p, size);
    if (sq == null) return;
    final sel = _selected;
    if (sel != null && sel != sq && await _tryMove(sel, sq)) {
      setState(() => _selected = null);
      return;
    }
    setState(() => _selected = sq != sel && _canMoveFrom(sq) ? sq : null);
  }

  void _onDragStart(Offset p, double size) {
    final sq = _squareAt(p, size);
    if (sq == null || !_canMoveFrom(sq)) return;
    setState(() {
      _dragFrom = sq;
      _selected = sq;
      _dragPos = p;
    });
  }

  void _onDragEnd(double size) async {
    final from = _dragFrom, pos = _dragPos;
    setState(() {
      _dragFrom = null;
      _dragPos = null;
    });
    if (from == null || pos == null) return;
    final to = _squareAt(pos, size);
    _dropped = true;
    if (to != null && to != from && await _tryMove(from, to)) {
      setState(() => _selected = null);
    }
  }

  @override
  Widget build(BuildContext context) {
    return AspectRatio(
      aspectRatio: 1,
      child: LayoutBuilder(
        builder: (context, constraints) {
          final size = constraints.maxWidth / 8;
          final targets = _targets(_selected);
          final last = widget.lastMove;
          final children = <Widget>[];

          for (var sq = 0; sq < 64; sq++) {
            final o = _origin(sq, size);
            final dark = (sq % 8 + sq ~/ 8) % 2 == 0;
            final highlight = sq == _selected
                ? _selectedColor
                : (last != null && last.contains(sq) ? _lastMoveColor : null);
            children.add(
              Positioned(
                left: o.dx,
                top: o.dy,
                width: size,
                height: size,
                child: Container(
                  color: dark ? _dark : _light,
                  foregroundDecoration: highlight == null ? null : BoxDecoration(color: highlight),
                  child: _coordinates(sq, dark, size),
                ),
              ),
            );
          }

          final king = widget.checkedKing;
          if (king != null) {
            final o = _origin(king, size);
            children.add(
              Positioned(
                left: o.dx,
                top: o.dy,
                width: size,
                height: size,
                child: const DecoratedBox(
                  decoration: BoxDecoration(
                    gradient: RadialGradient(colors: [Color(0xffff0000), Color(0x00ff0000)]),
                  ),
                ),
              ),
            );
          }

          for (final p in widget.pieces) {
            if (p.square == _dragFrom) continue;
            if (p.square == _animTo) continue;
            final o = _origin(p.square, size);
            children.add(
              Positioned(
                left: o.dx,
                top: o.dy,
                width: size,
                height: size,
                child: SvgPicture.asset(pieceAsset(p.white, p.role)),
              ),
            );
          }

          // the piece that just moved slides from its origin, above the others
          final moved = _animTo == null ? null : _pieceOn(_animTo!);
          if (moved != null && _animFrom != null && _animTo != _dragFrom) {
            children.add(
              TweenAnimationBuilder<Offset>(
                key: ValueKey(_animKey),
                tween: Tween(begin: _origin(_animFrom!, size), end: _origin(_animTo!, size)),
                duration: const Duration(milliseconds: 200),
                curve: Curves.easeOutCubic,
                builder: (context, o, child) =>
                    Positioned(left: o.dx, top: o.dy, width: size, height: size, child: child!),
                child: SvgPicture.asset(pieceAsset(moved.white, moved.role)),
              ),
            );
          }

          final hint = widget.hint;
          if (hint != null) {
            final half = Offset(size / 2, size / 2);
            children.add(
              Positioned.fill(
                child: IgnorePointer(
                  child: CustomPaint(
                    painter: _ArrowPainter(
                      from: _origin(hint[0], size) + half,
                      to: _origin(hint[1], size) + half,
                      width: size * 0.18,
                    ),
                  ),
                ),
              ),
            );
          }

          for (final sq in targets) {
            final o = _origin(sq, size);
            final capture = _pieceOn(sq) != null;
            children.add(
              Positioned(
                left: o.dx,
                top: o.dy,
                width: size,
                height: size,
                child: IgnorePointer(
                  child: Center(
                    child: Container(
                      width: capture ? size : size * 0.32,
                      height: capture ? size : size * 0.32,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: capture ? null : _dot,
                        border: capture ? Border.all(color: _dot, width: size * 0.08) : null,
                      ),
                    ),
                  ),
                ),
              ),
            );
          }

          final dragged = _dragFrom == null ? null : _pieceOn(_dragFrom!);
          if (dragged != null && _dragPos != null) {
            // the dragged piece is drawn larger and above the finger so it stays visible
            final s = size * 1.5;
            children.add(
              Positioned(
                left: _dragPos!.dx - s / 2,
                top: _dragPos!.dy - s * 0.9,
                width: s,
                height: s,
                child: IgnorePointer(child: SvgPicture.asset(pieceAsset(dragged.white, dragged.role))),
              ),
            );
          }

          return GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTapUp: (d) => _onTap(d.localPosition, size),
            onPanStart: (d) => _onDragStart(d.localPosition, size),
            onPanUpdate: (d) {
              if (_dragFrom != null) setState(() => _dragPos = d.localPosition);
            },
            onPanEnd: (_) => _onDragEnd(size),
            onPanCancel: () => setState(() {
              _dragFrom = null;
              _dragPos = null;
            }),
            child: Stack(clipBehavior: Clip.none, children: children),
          );
        },
      ),
    );
  }

  /// File letters on the bottom row and rank numbers on the left column.
  Widget? _coordinates(int sq, bool dark, double size) {
    final file = sq % 8, rank = sq ~/ 8;
    final bottom = widget.flipped ? rank == 7 : rank == 0;
    final left = widget.flipped ? file == 7 : file == 0;
    if (!bottom && !left) return null;
    final style = TextStyle(fontSize: size * 0.2, fontWeight: FontWeight.bold, color: dark ? _light : _dark);
    return Stack(
      children: [
        if (left) Positioned(left: 2, top: 1, child: Text('${rank + 1}', style: style)),
        if (bottom)
          Positioned(right: 2, bottom: 0, child: Text(String.fromCharCode(97 + file), style: style)),
      ],
    );
  }
}

/// Arrow from the centre of one square to the centre of another.
class _ArrowPainter extends CustomPainter {
  _ArrowPainter({required this.from, required this.to, required this.width});

  final Offset from, to;
  final double width;

  @override
  void paint(Canvas canvas, Size size) {
    final delta = to - from;
    final length = delta.distance;
    if (length == 0) return;
    final dir = delta / length;
    final normal = Offset(-dir.dy, dir.dx);
    final headLength = width * 2.2;
    final headWidth = width * 1.6;
    final base = to - dir * headLength;
    final path = Path()
      ..moveTo((from + normal * width / 2).dx, (from + normal * width / 2).dy)
      ..lineTo((base + normal * width / 2).dx, (base + normal * width / 2).dy)
      ..lineTo((base + normal * headWidth).dx, (base + normal * headWidth).dy)
      ..lineTo(to.dx, to.dy)
      ..lineTo((base - normal * headWidth).dx, (base - normal * headWidth).dy)
      ..lineTo((base - normal * width / 2).dx, (base - normal * width / 2).dy)
      ..lineTo((from - normal * width / 2).dx, (from - normal * width / 2).dy)
      ..close();
    canvas.drawPath(path, Paint()..color = _hintColor);
  }

  @override
  bool shouldRepaint(_ArrowPainter old) => old.from != from || old.to != to || old.width != width;
}
