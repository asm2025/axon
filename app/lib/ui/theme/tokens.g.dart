// Generated from docs/design/system/tokens.json — do not edit.

import 'package:material_ui/material_ui.dart';

class AxonThemeTokens extends ThemeExtension<AxonThemeTokens> {
  const AxonThemeTokens({
    required this.ground,
    required this.surface,
    required this.raised,
    required this.line,
    required this.lineStrong,
    required this.ink,
    required this.inkMuted,
    required this.inkFaint,
    required this.inkLogo,
    required this.signal,
    required this.accent,
    required this.onAccent,
    required this.accentSoft,
    required this.focus,
    required this.success,
    required this.warning,
    required this.danger,
    required this.shadowFloat,
  });

  final Color ground;
  final Color surface;
  final Color raised;
  final Color line;
  final Color lineStrong;
  final Color ink;
  final Color inkMuted;
  final Color inkFaint;
  final Color inkLogo;
  final Color signal;
  final Color accent;
  final Color onAccent;
  final Color accentSoft;
  final Color focus;
  final Color success;
  final Color warning;
  final Color danger;
  final BoxShadow shadowFloat;

  static const AxonThemeTokens dark = AxonThemeTokens(
    ground: Color(0xFF121012),
    surface: Color(0xFF1B181A),
    raised: Color(0xFF242022),
    line: Color(0xFF2F2A2D),
    lineStrong: Color(0xFF756C70),
    ink: Color(0xFFF4EFF1),
    inkMuted: Color(0xFFAEA4A9),
    inkFaint: Color(0xFF8C8388),
    inkLogo: Color(0xFFF4EFF1),
    signal: Color(0xFFF04F1C),
    accent: Color(0xFFFF5A26),
    onAccent: Color(0xFF121012),
    accentSoft: Color(0xFF2B1912),
    focus: Color(0xFFFF5A26),
    success: Color(0xFF4CC38A),
    warning: Color(0xFFF2B33D),
    danger: Color(0xFFF2557A),
    shadowFloat: BoxShadow(
      color: Color(0x80000000),
      offset: Offset(0, 12),
      blurRadius: 32,
    ),
  );

  static const AxonThemeTokens light = AxonThemeTokens(
    ground: Color(0xFFF6F3F1),
    surface: Color(0xFFFFFFFF),
    raised: Color(0xFFF1ECE9),
    line: Color(0xFFE5DDD9),
    lineStrong: Color(0xFF8F858A),
    ink: Color(0xFF1D1A1C),
    inkMuted: Color(0xFF5F565B),
    inkFaint: Color(0xFF776E73),
    inkLogo: Color(0xFF1D1A1C),
    signal: Color(0xFFF04F1C),
    accent: Color(0xFFC43A0B),
    onAccent: Color(0xFFFFFFFF),
    accentSoft: Color(0xFFFDEEE7),
    focus: Color(0xFFC43A0B),
    success: Color(0xFF1D7A4F),
    warning: Color(0xFF8A5A00),
    danger: Color(0xFFB4183F),
    shadowFloat: BoxShadow(
      color: Color(0x1F1D1A1C),
      offset: Offset(0, 12),
      blurRadius: 32,
    ),
  );

  @override
  AxonThemeTokens copyWith({
    Color? ground,
    Color? surface,
    Color? raised,
    Color? line,
    Color? lineStrong,
    Color? ink,
    Color? inkMuted,
    Color? inkFaint,
    Color? inkLogo,
    Color? signal,
    Color? accent,
    Color? onAccent,
    Color? accentSoft,
    Color? focus,
    Color? success,
    Color? warning,
    Color? danger,
    BoxShadow? shadowFloat,
  }) {
    return AxonThemeTokens(
      ground: ground ?? this.ground,
      surface: surface ?? this.surface,
      raised: raised ?? this.raised,
      line: line ?? this.line,
      lineStrong: lineStrong ?? this.lineStrong,
      ink: ink ?? this.ink,
      inkMuted: inkMuted ?? this.inkMuted,
      inkFaint: inkFaint ?? this.inkFaint,
      inkLogo: inkLogo ?? this.inkLogo,
      signal: signal ?? this.signal,
      accent: accent ?? this.accent,
      onAccent: onAccent ?? this.onAccent,
      accentSoft: accentSoft ?? this.accentSoft,
      focus: focus ?? this.focus,
      success: success ?? this.success,
      warning: warning ?? this.warning,
      danger: danger ?? this.danger,
      shadowFloat: shadowFloat ?? this.shadowFloat,
    );
  }

  @override
  AxonThemeTokens lerp(
    covariant ThemeExtension<AxonThemeTokens>? other,
    double t,
  ) {
    if (other is! AxonThemeTokens) {
      return this;
    }
    return AxonThemeTokens(
      ground: Color.lerp(ground, other.ground, t)!,
      surface: Color.lerp(surface, other.surface, t)!,
      raised: Color.lerp(raised, other.raised, t)!,
      line: Color.lerp(line, other.line, t)!,
      lineStrong: Color.lerp(lineStrong, other.lineStrong, t)!,
      ink: Color.lerp(ink, other.ink, t)!,
      inkMuted: Color.lerp(inkMuted, other.inkMuted, t)!,
      inkFaint: Color.lerp(inkFaint, other.inkFaint, t)!,
      inkLogo: Color.lerp(inkLogo, other.inkLogo, t)!,
      signal: Color.lerp(signal, other.signal, t)!,
      accent: Color.lerp(accent, other.accent, t)!,
      onAccent: Color.lerp(onAccent, other.onAccent, t)!,
      accentSoft: Color.lerp(accentSoft, other.accentSoft, t)!,
      focus: Color.lerp(focus, other.focus, t)!,
      success: Color.lerp(success, other.success, t)!,
      warning: Color.lerp(warning, other.warning, t)!,
      danger: Color.lerp(danger, other.danger, t)!,
      shadowFloat: BoxShadow.lerp(shadowFloat, other.shadowFloat, t)!,
    );
  }
}

abstract final class AxonSpacing {
  static const double space1 = 4;
  static const double space2 = 8;
  static const double space3 = 12;
  static const double space4 = 16;
  static const double space5 = 24;
  static const double space6 = 32;
  static const double space7 = 48;
  static const double space8 = 64;
}

abstract final class AxonRadius {
  static const double xs = 3;
  static const double sm = 6;
  static const double md = 10;
  static const double lg = 16;
  static const double full = 999;
}

abstract final class AxonLayout {
  static const double sidebarWidth = 248;
  static const double railWidth = 64;
  static const double contentMax = 1120;
  static const double chatMeasure = 720;
  static const double hairline = 1;
  static const double focusWidth = 2;
}

abstract final class AxonFonts {
  static const String display = 'Bricolage Grotesque';
  static const List<String> displayFallback = ['Onest'];
  static const String sans = 'Onest';
  static const List<String> sansFallback = ['Segoe UI'];
  static const String mono = 'JetBrains Mono';
  static const List<String> monoFallback = ['SF Mono', 'Menlo', 'Consolas'];
}

abstract final class AxonTypography {
  static const TextStyle displayXl = TextStyle(
    fontFamily: 'Bricolage Grotesque',
    fontFamilyFallback: ['Onest'],
    fontSize: 56,
    height: 60 / 56,
    fontWeight: FontWeight.w700,
    letterSpacing: -1.68,
  );
  static const TextStyle displayLg = TextStyle(
    fontFamily: 'Bricolage Grotesque',
    fontFamilyFallback: ['Onest'],
    fontSize: 40,
    height: 44 / 40,
    fontWeight: FontWeight.w700,
    letterSpacing: -1,
  );
  static const TextStyle heading1 = TextStyle(
    fontFamily: 'Bricolage Grotesque',
    fontFamilyFallback: ['Onest'],
    fontSize: 28,
    height: 32 / 28,
    fontWeight: FontWeight.w700,
    letterSpacing: -0.56,
  );
  static const TextStyle heading2 = TextStyle(
    fontFamily: 'Bricolage Grotesque',
    fontFamilyFallback: ['Onest'],
    fontSize: 20,
    height: 26 / 20,
    fontWeight: FontWeight.w600,
    letterSpacing: -0.3,
  );
  static const TextStyle heading3 = TextStyle(
    fontFamily: 'Bricolage Grotesque',
    fontFamilyFallback: ['Onest'],
    fontSize: 16,
    height: 22 / 16,
    fontWeight: FontWeight.w600,
    letterSpacing: -0.16,
  );
  static const TextStyle bodyLg = TextStyle(
    fontFamily: 'Onest',
    fontFamilyFallback: ['Segoe UI'],
    fontSize: 16,
    height: 26 / 16,
    fontWeight: FontWeight.w400,
    letterSpacing: 0,
  );
  static const TextStyle body = TextStyle(
    fontFamily: 'Onest',
    fontFamilyFallback: ['Segoe UI'],
    fontSize: 14,
    height: 22 / 14,
    fontWeight: FontWeight.w400,
    letterSpacing: 0,
  );
  static const TextStyle bodyStrong = TextStyle(
    fontFamily: 'Onest',
    fontFamilyFallback: ['Segoe UI'],
    fontSize: 14,
    height: 22 / 14,
    fontWeight: FontWeight.w500,
    letterSpacing: 0,
  );
  static const TextStyle caption = TextStyle(
    fontFamily: 'Onest',
    fontFamilyFallback: ['Segoe UI'],
    fontSize: 12,
    height: 18 / 12,
    fontWeight: FontWeight.w400,
    letterSpacing: 0,
  );
  static const TextStyle eyebrow = TextStyle(
    fontFamily: 'JetBrains Mono',
    fontFamilyFallback: ['SF Mono', 'Menlo', 'Consolas'],
    fontSize: 11,
    height: 16 / 11,
    fontWeight: FontWeight.w500,
    letterSpacing: 0.88,
  );
  static const TextStyle labelMono = TextStyle(
    fontFamily: 'JetBrains Mono',
    fontFamilyFallback: ['SF Mono', 'Menlo', 'Consolas'],
    fontSize: 12,
    height: 16 / 12,
    fontWeight: FontWeight.w500,
    letterSpacing: 0.24,
  );
  static const TextStyle metric = TextStyle(
    fontFamily: 'JetBrains Mono',
    fontFamilyFallback: ['SF Mono', 'Menlo', 'Consolas'],
    fontSize: 13,
    height: 20 / 13,
    fontWeight: FontWeight.w500,
    letterSpacing: 0,
  );
  static const TextStyle metricLg = TextStyle(
    fontFamily: 'JetBrains Mono',
    fontFamilyFallback: ['SF Mono', 'Menlo', 'Consolas'],
    fontSize: 28,
    height: 32 / 28,
    fontWeight: FontWeight.w600,
    letterSpacing: -0.28,
  );
  static const TextStyle code = TextStyle(
    fontFamily: 'JetBrains Mono',
    fontFamilyFallback: ['SF Mono', 'Menlo', 'Consolas'],
    fontSize: 13,
    height: 20 / 13,
    fontWeight: FontWeight.w400,
    letterSpacing: 0,
  );
}
