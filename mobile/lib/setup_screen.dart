// Home screen: game mode and its options.

import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';

import 'board.dart';
import 'game_screen.dart';
import 'i18n.dart';
import 'settings.dart';
import 'src/rust/api/chess.dart';

class SetupScreen extends StatefulWidget {
  const SetupScreen({super.key, required this.settings, required this.onLanguage});

  final Settings settings;
  final VoidCallback onLanguage;

  @override
  State<SetupScreen> createState() => _SetupScreenState();
}

class _SetupScreenState extends State<SetupScreen> {
  Settings get s => widget.settings;

  void _update(VoidCallback change) {
    setState(change);
    s.save();
  }

  bool get _hasLevels => s.engine == EngineKind.miniMax || s.engine == EngineKind.mcts;

  @override
  Widget build(BuildContext context) {
    final tr = s.tr;
    final scheme = Theme.of(context).colorScheme;
    return Scaffold(
      body: DecoratedBox(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [scheme.primaryContainer, scheme.surface, scheme.surface],
          ),
        ),
        child: SafeArea(
          child: ListView(
            padding: const EdgeInsets.fromLTRB(20, 8, 20, 24),
            children: [
              Align(alignment: Alignment.centerRight, child: _languageMenu(tr)),
              _Hero(tr: tr),
              const SizedBox(height: 28),
              _ModeCard(
                icon: Icons.memory,
                title: tr.vsComputer,
                subtitle: tr.vsComputerHint,
                selected: s.mode == GameMode.engine,
                onTap: () => _update(() => s.mode = GameMode.engine),
              ),
              const SizedBox(height: 12),
              _ModeCard(
                icon: Icons.people_alt_outlined,
                title: tr.twoPlayers,
                subtitle: tr.twoPlayersHint,
                selected: s.mode == GameMode.twoPlayers,
                onTap: () => _update(() => s.mode = GameMode.twoPlayers),
              ),
              const SizedBox(height: 20),
              AnimatedSize(
                duration: const Duration(milliseconds: 250),
                curve: Curves.easeOutCubic,
                alignment: Alignment.topCenter,
                child: s.mode == GameMode.engine ? _engineOptions(tr) : _twoPlayerOptions(tr),
              ),
              const SizedBox(height: 28),
              FilledButton.icon(
                icon: const Icon(Icons.play_arrow_rounded, size: 28),
                label: Text(tr.play, style: const TextStyle(fontSize: 18, fontWeight: FontWeight.w600)),
                style: FilledButton.styleFrom(
                  minimumSize: const Size.fromHeight(58),
                  shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(18)),
                ),
                onPressed: () =>
                    Navigator.of(context).push(MaterialPageRoute(builder: (_) => GameScreen(settings: s))),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _languageMenu(Tr tr) => PopupMenuButton<Language>(
    icon: const Icon(Icons.translate),
    tooltip: tr.languageLabel,
    onSelected: (l) {
      _update(() => s.language = l);
      widget.onLanguage();
    },
    itemBuilder: (_) => [
      for (final l in Language.values)
        CheckedPopupMenuItem(value: l, checked: l == s.language, child: Text(tr.languageName(l))),
    ],
  );

  Widget _engineOptions(Tr tr) => _OptionsCard(
    children: [
      _Label(tr.yourColor),
      Row(
        children: [
          for (final (color, label, icon) in [
            (HumanColor.white, tr.white, _pieceIcon(true)),
            (HumanColor.random, tr.random, const Icon(Icons.shuffle, size: 32)),
            (HumanColor.black, tr.black, _pieceIcon(false)),
          ])
            Expanded(
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 4),
                child: _ColorTile(
                  icon: icon,
                  label: label,
                  selected: s.humanColor == color,
                  onTap: () => _update(() => s.humanColor = color),
                ),
              ),
            ),
        ],
      ),
      const SizedBox(height: 20),
      _Label(tr.opponent),
      Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          for (final kind in EngineKind.values)
            ChoiceChip(
              label: Text(tr.engineName(kind)),
              selected: s.engine == kind,
              onSelected: (_) => _update(() => s.engine = kind),
            ),
        ],
      ),
      if (_hasLevels) ...[
        const SizedBox(height: 20),
        _Label(tr.level, value: '${s.level}'),
        Slider(
          value: s.level.toDouble(),
          min: 1,
          max: maxLevel().toDouble(),
          divisions: maxLevel() - 1,
          label: '${s.level}',
          onChanged: (v) => _update(() => s.level = v.round()),
        ),
        _Label(tr.timePerMove, value: tr.seconds(s.secondsPerMove)),
        Slider(
          value: s.secondsPerMove,
          min: 0.5,
          max: 10,
          divisions: 19,
          label: tr.seconds(s.secondsPerMove),
          onChanged: (v) => _update(() => s.secondsPerMove = v),
        ),
      ],
    ],
  );

  Widget _twoPlayerOptions(Tr tr) => _OptionsCard(
    children: [
      SwitchListTile(
        contentPadding: EdgeInsets.zero,
        secondary: const Icon(Icons.screen_rotation_alt),
        title: Text(tr.autoFlip),
        value: s.autoFlip,
        onChanged: (v) => _update(() => s.autoFlip = v),
      ),
    ],
  );

  Widget _pieceIcon(bool white) => SvgPicture.asset(pieceAsset(white, PieceRole.king), width: 36, height: 36);
}

/// Title with a few pieces above it.
class _Hero extends StatelessWidget {
  const _Hero({required this.tr});

  final Tr tr;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    const roles = [PieceRole.knight, PieceRole.queen, PieceRole.king, PieceRole.rook];
    return Column(
      children: [
        Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            for (var i = 0; i < roles.length; i++)
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 2),
                child: SvgPicture.asset(
                  pieceAsset(i.isEven, roles[i]),
                  width: i == 1 || i == 2 ? 64 : 48,
                  height: i == 1 || i == 2 ? 64 : 48,
                ),
              ),
          ],
        ),
        const SizedBox(height: 12),
        Text(
          tr.appTitle,
          style: theme.textTheme.displaySmall?.copyWith(fontWeight: FontWeight.w800, letterSpacing: -0.5),
        ),
        const SizedBox(height: 4),
        Text(
          tr.subtitle,
          style: theme.textTheme.bodyLarge?.copyWith(color: theme.colorScheme.onSurfaceVariant),
        ),
      ],
    );
  }
}

class _ModeCard extends StatelessWidget {
  const _ModeCard({
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.selected,
    required this.onTap,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return AnimatedContainer(
      duration: const Duration(milliseconds: 200),
      decoration: BoxDecoration(
        color: selected ? scheme.primaryContainer : scheme.surfaceContainerLow,
        borderRadius: BorderRadius.circular(20),
        border: Border.all(color: selected ? scheme.primary : scheme.outlineVariant, width: selected ? 2 : 1),
        boxShadow: selected
            ? [
                BoxShadow(
                  color: scheme.primary.withValues(alpha: 0.25),
                  blurRadius: 16,
                  offset: const Offset(0, 6),
                ),
              ]
            : null,
      ),
      child: Material(
        type: MaterialType.transparency,
        child: InkWell(
          borderRadius: BorderRadius.circular(20),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Row(
              children: [
                CircleAvatar(
                  radius: 26,
                  backgroundColor: selected ? scheme.primary : scheme.surfaceContainerHighest,
                  foregroundColor: selected ? scheme.onPrimary : scheme.onSurfaceVariant,
                  child: Icon(icon, size: 28),
                ),
                const SizedBox(width: 16),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(title, style: theme.textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700)),
                      const SizedBox(height: 2),
                      Text(
                        subtitle,
                        style: theme.textTheme.bodyMedium?.copyWith(color: scheme.onSurfaceVariant),
                      ),
                    ],
                  ),
                ),
                AnimatedOpacity(
                  opacity: selected ? 1 : 0,
                  duration: const Duration(milliseconds: 200),
                  child: Icon(Icons.check_circle, color: scheme.primary),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _ColorTile extends StatelessWidget {
  const _ColorTile({required this.icon, required this.label, required this.selected, required this.onTap});

  final Widget icon;
  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return AnimatedContainer(
      duration: const Duration(milliseconds: 200),
      decoration: BoxDecoration(
        color: selected ? scheme.primaryContainer : scheme.surface,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: selected ? scheme.primary : scheme.outlineVariant, width: selected ? 2 : 1),
      ),
      child: Material(
        type: MaterialType.transparency,
        child: InkWell(
          borderRadius: BorderRadius.circular(16),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(vertical: 12),
            child: Column(
              children: [
                SizedBox(height: 36, child: Center(child: icon)),
                const SizedBox(height: 6),
                Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.labelLarge?.copyWith(fontWeight: selected ? FontWeight.w700 : null),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _OptionsCard extends StatelessWidget {
  const _OptionsCard({required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Container(
    width: double.infinity,
    padding: const EdgeInsets.all(16),
    decoration: BoxDecoration(
      color: Theme.of(context).colorScheme.surfaceContainerLow,
      borderRadius: BorderRadius.circular(20),
    ),
    child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: children),
  );
}

class _Label extends StatelessWidget {
  const _Label(this.text, {this.value});

  final String text;
  final String? value;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Row(
        children: [
          Text(text, style: theme.textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600)),
          const Spacer(),
          if (value != null)
            Text(
              value!,
              style: theme.textTheme.titleSmall?.copyWith(
                color: theme.colorScheme.primary,
                fontWeight: FontWeight.w700,
              ),
            ),
        ],
      ),
    );
  }
}
