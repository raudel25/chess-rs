import 'package:flutter/material.dart';

import 'settings.dart';
import 'setup_screen.dart';
import 'src/rust/frb_generated.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  final settings = await Settings.load();
  runApp(ChessApp(settings: settings));
}

class ChessApp extends StatefulWidget {
  const ChessApp({super.key, required this.settings});

  final Settings settings;

  @override
  State<ChessApp> createState() => _ChessAppState();
}

class _ChessAppState extends State<ChessApp> {
  @override
  Widget build(BuildContext context) {
    final seed = const Color(0xff8b5a2b);
    return MaterialApp(
      title: widget.settings.tr.appTitle,
      debugShowCheckedModeBanner: false,
      theme: ThemeData(colorSchemeSeed: seed, useMaterial3: true),
      darkTheme: ThemeData(colorSchemeSeed: seed, brightness: Brightness.dark, useMaterial3: true),
      home: SetupScreen(settings: widget.settings, onLanguage: () => setState(() {})),
    );
  }
}
