import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;

import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/l10n/generated/app_localizations.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/ui/theme/axon_theme.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/theme/tokens.g.dart';
import 'package:axon/ui/widgets/axon_button.dart';
import 'package:axon/ui/widgets/axon_input.dart';
import 'package:axon/ui/widgets/axon_logo.dart';
import 'package:axon/ui/widgets/focus_ring.dart';
import 'package:axon/ui/widgets/problem_alert.dart';
import 'package:axon/ui/widgets/status_badge.dart';
import 'package:axon/ui/widgets/theme_switcher.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support.dart';

const _config = AppConfig(
  env: AppEnv.development,
  defaultApiBaseUrl: 'https://axongw.local:44410',
);

Future<void> _pump(
  WidgetTester tester,
  Widget child, {
  Brightness brightness = Brightness.light,
  bool disableAnimations = false,
}) async {
  await tester.pumpWidget(
    ProviderScope(
      overrides: [appConfigProvider.overrideWithValue(_config)],
      child: MaterialApp(
        theme: buildAxonTheme(brightness),
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: Builder(
          builder: (context) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(disableAnimations: disableAnimations),
            child: Scaffold(body: child),
          ),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

double _ratio(Color foreground, Color background) {
  final lighter = math.max(
    foreground.computeLuminance(),
    background.computeLuminance(),
  );
  final darker = math.min(
    foreground.computeLuminance(),
    background.computeLuminance(),
  );
  return (lighter + 0.05) / (darker + 0.05);
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(useMemoryPreferences);

  testWidgets('env_chip_shows_warning_triangle_only_for_production', (
    tester,
  ) async {
    await _pump(
      tester,
      const Column(
        children: [
          AxonEnvChip(env: 'development'),
          AxonEnvChip(env: 'qa'),
          AxonEnvChip(env: 'production'),
        ],
      ),
    );
    expect(find.text('▲'), findsOneWidget);
    expect(find.text('production'), findsOneWidget);
  });

  testWidgets(
    'problem_alert_translates_error_code_and_renders_code_and_request_id_in_mono',
    (tester) async {
      late AppLocalizations l10n;
      await _pump(
        tester,
        Builder(
          builder: (context) {
            l10n = AppLocalizations.of(context)!;
            return ProblemAlert(
              l10n: l10n,
              code: ErrorCode.accountDisabled,
              requestId: 'req-123',
            );
          },
        ),
      );
      expect(find.text(l10n.errorsAccountDisabled), findsOneWidget);
      expect(find.textContaining('account_disabled'), findsOneWidget);
      expect(find.textContaining('req-123'), findsOneWidget);
      final mono = tester.widget<Text>(find.textContaining('req-123'));
      expect(mono.style?.fontFamily, AxonFonts.mono);
    },
  );

  testWidgets('theme_switcher_compact_and_labeled_toggle_theme_mode', (
    tester,
  ) async {
    await _pump(
      tester,
      const Column(
        children: [
          ThemeSwitcher(),
          ThemeSwitcher(variant: ThemeSwitcherVariant.labeled),
        ],
      ),
    );
    final container = ProviderScope.containerOf(
      tester.element(find.byType(ThemeSwitcher).first),
    );
    await tester.tap(
      find
          .byWidgetPredicate(
            (widget) => widget is Tooltip && widget.message == 'Light',
          )
          .first,
    );
    await tester.pumpAndSettle();
    expect(container.read(themeControllerProvider), ThemeMode.light);
    await tester.tap(find.text('Dark').last);
    await tester.pumpAndSettle();
    expect(container.read(themeControllerProvider), ThemeMode.dark);
  });

  testWidgets(
    'axon_button_meets_44px_min_height_on_touch_and_shows_loading_text',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(360, 800));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      await _pump(
        tester,
        Center(
          child: AxonButton(
            label: 'Sign in',
            loadingLabel: 'Signing in…',
            onPressed: () {},
          ),
        ),
      );
      expect(
        tester.getSize(find.byType(AxonButton)).height,
        greaterThanOrEqualTo(44),
      );
      expect(find.text('Signing in…'), findsOneWidget);
    },
  );

  test('error_code_wire_names_match_the_api', () {
    final spec = jsonDecode(
      File('../backend/openapi.json').readAsStringSync(),
    ) as Map<String, dynamic>;
    final schemas =
        (spec['components'] as Map<String, dynamic>)['schemas']
            as Map<String, dynamic>;
    final wire = (schemas['ErrorCode'] as Map<String, dynamic>)['enum'] as List;
    expect(
      ErrorCode.values
          .where((code) => code != ErrorCode.unknown)
          .map(errorCodeWireName),
      unorderedEquals(wire),
    );
  });

  test('text_and_focus_ring_tokens_meet_wcag_aa_in_both_themes', () {
    for (final tokens in [AxonThemeTokens.light, AxonThemeTokens.dark]) {
      for (final surface in [tokens.ground, tokens.surface, tokens.raised]) {
        expect(_ratio(tokens.ink, surface), greaterThanOrEqualTo(4.5));
        expect(_ratio(tokens.inkMuted, surface), greaterThanOrEqualTo(4.5));
      }
      expect(_ratio(tokens.onAccent, tokens.accent), greaterThanOrEqualTo(4.5));
      expect(_ratio(tokens.focus, tokens.ground), greaterThanOrEqualTo(3));
      expect(_ratio(tokens.focus, tokens.surface), greaterThanOrEqualTo(3));
    }
  });

  testWidgets('design_system_widgets_meet_accessibility_guidelines', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(360, 800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    final handle = tester.ensureSemantics();
    for (final brightness in [Brightness.light, Brightness.dark]) {
      await _pump(
        tester,
        Builder(
          builder: (context) => SingleChildScrollView(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const AxonLockup(height: 36),
                const SizedBox(height: 16),
                AxonButton(label: 'Sign in', onPressed: () {}),
                const SizedBox(height: 16),
                const AxonTextField(label: 'Name', placeholder: 'ci-runner'),
                const SizedBox(height: 16),
                const ThemeSwitcher(),
                const SizedBox(height: 16),
                const AxonEnvChip(env: 'production'),
                const SizedBox(height: 16),
                const AxonStatusBadge(status: AxonStatus.ok, label: 'Healthy'),
                const SizedBox(height: 16),
                ProblemAlert(
                  l10n: AppLocalizations.of(context)!,
                  code: ErrorCode.accountDisabled,
                  requestId: 'req-1',
                ),
              ],
            ),
          ),
        ),
        brightness: brightness,
      );
      await expectLater(tester, meetsGuideline(textContrastGuideline));
      await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
    }
    handle.dispose();
  });

  testWidgets(
    'widgets_show_a_2px_focus_outline_and_skip_motion_when_animations_are_disabled',
    (tester) async {
      await _pump(
        tester,
        Center(
          child: AxonButton(label: 'Save', onPressed: () {}),
        ),
        disableAnimations: true,
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
      final containerFinder = find.descendant(
        of: find.byType(AxonButton),
        matching: find.byType(AnimatedContainer),
      );
      final animated = tester.widget<AnimatedContainer>(containerFinder);
      expect(animated.duration, Duration.zero);
      final ring = tester.widget<CustomPaint>(visibleFocusRings());
      final painter = ring.foregroundPainter! as AxonFocusRingPainter;
      expect(painter.color, AxonThemeTokens.light.focus);
      final size = tester.getSize(visibleFocusRings());
      expect(
        (Canvas canvas) => painter.paint(canvas, size),
        paints..rrect(
          rrect: RRect.fromRectAndRadius(
            (Offset.zero & size).inflate(3),
            const Radius.circular(AxonRadius.sm + 3),
          ),
          color: AxonThemeTokens.light.focus,
          strokeWidth: 2,
          style: PaintingStyle.stroke,
        ),
      );
    },
  );

  testWidgets('problem_alert_localizes_non_problem_error_kinds', (
    tester,
  ) async {
    late AppLocalizations l10n;
    await _pump(
      tester,
      Builder(
        builder: (context) {
          l10n = AppLocalizations.of(context)!;
          return Column(
            children: [
              ProblemAlert.fromApi(
                l10n,
                const ApiError(kind: ApiErrorKind.network, title: 'dial'),
              ),
              ProblemAlert.fromApi(
                l10n,
                const ApiError(kind: ApiErrorKind.storage, title: 'store'),
              ),
            ],
          );
        },
      ),
    );
    expect(find.text(l10n.errorsNetworkError), findsOneWidget);
    expect(find.text(l10n.errorsStorageError), findsOneWidget);
    expect(find.text('dial'), findsNothing);
    expect(find.text('store'), findsNothing);
  });
}
