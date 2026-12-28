import 'package:material_ui/material_ui.dart';

import 'tokens.g.dart';

/// Whether controls should use touch-sized targets (44 px) rather than desktop sizes.
bool isTouchLayout(BuildContext context) {
  final platform = Theme.of(context).platform;
  return platform == TargetPlatform.android ||
      platform == TargetPlatform.iOS ||
      MediaQuery.sizeOf(context).width < 600;
}

/// The axon Material theme built from the design-system tokens.
ThemeData buildAxonTheme(Brightness brightness) {
  final tokens = brightness == Brightness.dark
      ? AxonThemeTokens.dark
      : AxonThemeTokens.light;
  final scheme =
      ColorScheme.fromSeed(
        seedColor: tokens.accent,
        brightness: brightness,
      ).copyWith(
        primary: tokens.accent,
        onPrimary: tokens.onAccent,
        secondary: tokens.raised,
        onSecondary: tokens.ink,
        error: tokens.danger,
        onError: tokens.onAccent,
        surface: tokens.surface,
        onSurface: tokens.ink,
        outline: tokens.lineStrong,
        outlineVariant: tokens.line,
        shadow: Colors.transparent,
        scrim: tokens.ground,
      );
  final textTheme = TextTheme(
    displayLarge: AxonTypography.displayLg.copyWith(color: tokens.ink),
    displayMedium: AxonTypography.displayXl.copyWith(color: tokens.ink),
    headlineLarge: AxonTypography.heading1.copyWith(color: tokens.ink),
    headlineMedium: AxonTypography.heading2.copyWith(color: tokens.ink),
    headlineSmall: AxonTypography.heading3.copyWith(color: tokens.ink),
    titleLarge: AxonTypography.heading2.copyWith(color: tokens.ink),
    titleMedium: AxonTypography.heading3.copyWith(color: tokens.ink),
    titleSmall: AxonTypography.bodyStrong.copyWith(color: tokens.ink),
    bodyLarge: AxonTypography.bodyLg.copyWith(color: tokens.ink),
    bodyMedium: AxonTypography.body.copyWith(color: tokens.ink),
    bodySmall: AxonTypography.caption.copyWith(color: tokens.inkMuted),
    labelLarge: AxonTypography.bodyStrong.copyWith(color: tokens.ink),
    labelMedium: AxonTypography.labelMono.copyWith(color: tokens.inkMuted),
    labelSmall: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
  );
  return ThemeData(
    useMaterial3: true,
    brightness: brightness,
    scaffoldBackgroundColor: tokens.ground,
    canvasColor: tokens.ground,
    colorScheme: scheme,
    dividerColor: tokens.line,
    // `AxonFocusRing` shows focus; a fill would hide the control's own colors.
    focusColor: Colors.transparent,
    splashColor: Colors.transparent,
    highlightColor: Colors.transparent,
    hoverColor: tokens.raised,
    materialTapTargetSize: MaterialTapTargetSize.padded,
    textTheme: textTheme,
    extensions: [tokens],
    dividerTheme: DividerThemeData(
      color: tokens.line,
      thickness: AxonLayout.hairline,
      space: 1,
    ),
    dialogTheme: DialogThemeData(
      backgroundColor: tokens.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(AxonRadius.md),
        side: BorderSide(color: tokens.line),
      ),
    ),
    popupMenuTheme: PopupMenuThemeData(color: tokens.surface),
    bottomSheetTheme: BottomSheetThemeData(
      backgroundColor: tokens.surface,
      modalBackgroundColor: tokens.surface,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(
          top: Radius.circular(AxonRadius.lg),
        ),
      ),
    ),
  );
}

/// Shorthand for the active theme's tokens.
extension AxonTokensContext on BuildContext {
  AxonThemeTokens get axonTokens =>
      Theme.of(this).extension<AxonThemeTokens>() ?? AxonThemeTokens.dark;
}

TextStyle tabularNumbers(TextStyle style) =>
    style.copyWith(fontFeatures: const [FontFeature.tabularFigures()]);
