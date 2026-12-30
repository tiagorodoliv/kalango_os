import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// Fonte dos números de pareamento, como no terminal e no relógio do KalangOS.
const monoFont = 'JetBrains Mono';

/// Cores e fontes do KalangOS (as de `ui/theme.slint`).
ThemeData linkTheme(Brightness brightness) {
  final dark = brightness == Brightness.dark;
  const accent = Color(0xff3dd6f5);
  final panel = dark ? const Color(0xff0d1218) : Colors.white;
  final scheme = ColorScheme.fromSeed(seedColor: accent, brightness: brightness).copyWith(
    // O ciano claro não tem contraste sobre branco.
    primary: dark ? accent : const Color(0xff00677a),
    onPrimary: dark ? const Color(0xff07090d) : Colors.white,
    surface: dark ? const Color(0xff07090d) : const Color(0xffeef1f4),
    surfaceContainer: panel,
    surfaceContainerHigh: dark ? const Color(0xff131920) : const Color(0xffe9edf1),
    onSurface: dark ? const Color(0xffe6edf3) : const Color(0xff12181f),
    onSurfaceVariant: dark ? const Color(0xff8b98a5) : const Color(0xff4d5863),
    outlineVariant: dark ? const Color(0xff1e2a33) : const Color(0xffd4dbe2),
    error: dark ? const Color(0xfff07178) : const Color(0xffb3261e),
  );
  return ThemeData(
    colorScheme: scheme,
    fontFamily: 'Inter',
    scaffoldBackgroundColor: scheme.surface,
    appBarTheme: AppBarTheme(
      backgroundColor: scheme.surface,
      scrolledUnderElevation: 0,
      titleTextStyle: TextStyle(
        fontFamily: 'Inter',
        fontSize: 20,
        fontWeight: FontWeight.w600,
        color: scheme.onSurface,
      ),
      // Sem isto o sistema põe uma faixa clara atrás da barra de gestos.
      systemOverlayStyle: (dark ? SystemUiOverlayStyle.light : SystemUiOverlayStyle.dark).copyWith(
        statusBarColor: Colors.transparent,
        systemNavigationBarColor: scheme.surface,
        systemNavigationBarIconBrightness: dark ? Brightness.light : Brightness.dark,
        systemNavigationBarContrastEnforced: false,
      ),
    ),
    cardTheme: CardThemeData(
      color: panel,
      elevation: 0,
      margin: EdgeInsets.zero,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(16),
        side: BorderSide(color: scheme.outlineVariant),
      ),
    ),
  );
}
