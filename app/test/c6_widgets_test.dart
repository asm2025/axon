import 'dart:async';

import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/l10n/generated/app_localizations.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/ui/theme/axon_theme.dart';
import 'package:axon/ui/widgets/axon_button.dart';
import 'package:axon/ui/widgets/axon_dialog.dart';
import 'package:axon/ui/widgets/axon_link.dart';
import 'package:axon/ui/widgets/confirm_dialog.dart';
import 'package:axon/ui/widgets/copy_button.dart';
import 'package:axon/ui/widgets/page_header.dart';
import 'package:axon/ui/widgets/pagination.dart';
import 'package:axon/ui/widgets/section_panel.dart';
import 'package:axon/ui/widgets/user_status_badge.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const _config = AppConfig(
  env: AppEnv.development,
  defaultApiBaseUrl: 'https://axongw.local:44410',
);

Future<void> _pump(
  WidgetTester tester,
  Widget child, {
  Brightness brightness = Brightness.light,
  TargetPlatform platform = TargetPlatform.windows,
  Size size = const Size(1280, 800),
}) async {
  debugDefaultTargetPlatformOverride = platform;
  addTearDown(() => debugDefaultTargetPlatformOverride = null);
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [appConfigProvider.overrideWithValue(_config)],
      child: MaterialApp(
        theme: buildAxonTheme(brightness),
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: Scaffold(body: child),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

List<String> _duplicatedTooltips(WidgetTester tester) {
  final hits = <String>[];
  bool visit(SemanticsNode node) {
    if (node.label.isNotEmpty && node.tooltip.isNotEmpty) {
      hits.add('${node.label} / ${node.tooltip}');
    }
    node.visitChildren(visit);
    return true;
  }

  visit(
    tester.binding.renderViews.first.owner!.semanticsOwner!.rootSemanticsNode!,
  );
  return hits;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(useMemoryPreferences);

  testWidgets('user_status_badge_follows_design_system', (tester) async {
    await _pump(
      tester,
      const Column(
        children: [
          UserStatusBadge(status: UserStatus.active),
          UserStatusBadge(status: UserStatus.pending),
          UserStatusBadge(status: UserStatus.disabled),
          UserStatusBadge(status: UserStatus.unknown),
        ],
      ),
    );
    expect(find.text('●'), findsOneWidget);
    expect(find.text('○'), findsNWidgets(3));
    expect(find.text('active'), findsOneWidget);
    expect(find.text('pending'), findsOneWidget);
    expect(find.text('disabled'), findsOneWidget);
    expect(find.text('unknown'), findsOneWidget);
  });

  testWidgets(
    'confirm_dialog_requires_exact_text_match_when_confirm_value_is_set',
    (tester) async {
      var calls = 0;
      final completer = Completer<ApiError?>();
      await _pump(
        tester,
        Builder(
          builder: (context) => AxonButton(
            label: 'Open',
            onPressed: () => showAxonDialog<bool>(
              context: context,
              builder: (dialogContext) => AxonConfirmDialog(
                title: 'Delete team',
                description: 'Type the team name to confirm.',
                confirmLabel: 'Delete',
                pendingLabel: 'Deleting…',
                confirmValue: 'core-team',
                confirmInputLabel: 'Team name',
                errorExtraBuilder: (error) => const Text('extra guidance'),
                onConfirm: () async {
                  calls++;
                  return completer.future;
                },
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      expect(find.text('Delete team'), findsOneWidget);

      await tester.enterText(find.byType(TextField), 'Core-team');
      await tester.pump();
      await tester.tap(find.text('Delete'));
      await tester.pump();
      expect(calls, 0);

      await tester.enterText(find.byType(TextField), 'core-team');
      await tester.pump();
      await tester.tap(find.text('Delete'));
      await tester.pump();
      expect(calls, 1);
      expect(find.text('Deleting…'), findsOneWidget);
      expect(find.text('Delete'), findsNothing);

      completer.complete(
        const ApiError(
          kind: ApiErrorKind.problem,
          code: ErrorCode.serviceUnavailable,
          title: 'Service unavailable',
          status: 503,
        ),
      );
      await tester.pumpAndSettle();
      expect(
        find.text(
          'The service is temporarily unavailable. Try again in a moment.',
        ),
        findsOneWidget,
      );
      expect(find.text('extra guidance'), findsOneWidget);
      expect(find.text('Delete team'), findsOneWidget);
    },
  );

  testWidgets('non_dismissible_dialog_ignores_barrier_tap_and_escape', (
    tester,
  ) async {
    Future<void> open(BuildContext context, {required bool dismissible}) {
      return showAxonDialog<void>(
        context: context,
        dismissible: dismissible,
        builder: (ctx) => AxonDialog(
          title: dismissible ? 'Closable' : 'One time',
          dismissible: dismissible,
          actions: [
            AxonButton(
              label: dismissible ? 'Close it' : 'Done',
              onPressed: () => Navigator.of(ctx).pop(),
            ),
          ],
          child: Text(dismissible ? 'closable body' : 'secret body'),
        ),
      );
    }

    await _pump(
      tester,
      Builder(
        builder: (context) => Wrap(
          spacing: 8,
          children: [
            AxonButton(
              label: 'Open locked',
              onPressed: () => open(context, dismissible: false),
            ),
            AxonButton(
              label: 'Open normal',
              onPressed: () => open(context, dismissible: true),
            ),
          ],
        ),
      ),
    );

    await tester.tap(find.text('Open locked'));
    await tester.pumpAndSettle();
    expect(find.text('secret body'), findsOneWidget);
    await tester.tapAt(const Offset(4, 4));
    await tester.pumpAndSettle();
    expect(find.text('secret body'), findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.text('secret body'), findsOneWidget);
    await tester.tap(find.text('Done'));
    await tester.pumpAndSettle();
    expect(find.text('secret body'), findsNothing);

    await tester.tap(find.text('Open normal'));
    await tester.pumpAndSettle();
    expect(find.text('closable body'), findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.text('closable body'), findsNothing);
  });

  testWidgets('link_has_one_semantics_label_and_a_tap_action', (tester) async {
    final handle = tester.ensureSemantics();
    for (final expand in [false, true]) {
      var taps = 0;
      await _pump(
        tester,
        AxonLink(label: 'Core team', expand: expand, onTap: () => taps++),
      );
      expect(semanticsLabels(tester), ['Core team']);
      tester.semantics.tap(find.semantics.byLabel('Core team'));
      expect(taps, 1);
    }
    handle.dispose();
  });

  testWidgets('copy_button_handles_clipboard_failure_without_crashing', (
    tester,
  ) async {
    await _pump(
      tester,
      AxonCopyButton(
        value: 'axk_secret',
        writeClipboard: (_) async => throw PlatformException(code: 'denied'),
      ),
    );
    await tester.tap(find.text('Copy'));
    await tester.pumpAndSettle();
    expect(find.text('Copy failed'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('pagination_disables_bounds_and_emits_adjacent_pages', (
    tester,
  ) async {
    final changes = <int>[];
    await _pump(
      tester,
      AxonPagination(
        page: 1,
        pageSize: 50,
        total: 120,
        onPageChange: changes.add,
      ),
    );
    expect(find.text('1–50 of 120'), findsOneWidget);
    await tester.tap(find.text('Previous'));
    await tester.pump();
    expect(changes, isEmpty);
    await tester.tap(find.text('Next'));
    await tester.pump();
    expect(changes, [2]);
  });

  testWidgets('pagination_steps_back_when_page_is_past_the_end', (
    tester,
  ) async {
    final changes = <int>[];
    await _pump(
      tester,
      AxonPagination(
        page: 2,
        pageSize: 50,
        total: 50,
        onPageChange: changes.add,
      ),
    );
    await tester.pump();
    expect(changes, [1]);
    expect(find.text('51–50 of 50'), findsNothing);
  });

  testWidgets('primitives_meet_accessibility_and_no_duplicate_tooltips', (
    tester,
  ) async {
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
                AxonPageHeader(
                  eyebrow: 'Section',
                  title: 'Tokens',
                  description: 'Manage gateway tokens.',
                  actions: [
                    AxonButton(label: 'Create token', onPressed: () {}),
                    AxonButton(
                      label: 'Open dialog',
                      variant: AxonButtonVariant.secondary,
                      onPressed: () => showAxonDialog<void>(
                        context: context,
                        builder: (ctx) => AxonDialog(
                          title: 'Dialog title',
                          description: 'Dialog description.',
                          actions: [
                            AxonButton(
                              label: 'Done',
                              onPressed: () => Navigator.of(ctx).pop(),
                            ),
                          ],
                          child: const Text('Dialog body'),
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 16),
                const AxonSurfacePanel(
                  child: AxonKeyValueList(
                    rows: [
                      (label: 'Name', value: Text('Alice')),
                      (
                        label: 'Status',
                        value: UserStatusBadge(status: UserStatus.active),
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 16),
                const AxonCopyButton(value: 'axk_secret'),
                const SizedBox(height: 16),
                AxonPagination(
                  page: 2,
                  pageSize: 50,
                  total: 120,
                  onPageChange: (_) {},
                ),
                const SizedBox(height: 16),
                AxonButton(
                  label: 'Remove',
                  variant: AxonButtonVariant.ghostDanger,
                  onPressed: () {},
                ),
              ],
            ),
          ),
        ),
        brightness: brightness,
        platform: TargetPlatform.android,
        size: const Size(360, 800),
      );
      await expectLater(tester, meetsGuideline(textContrastGuideline));
      await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      expect(_duplicatedTooltips(tester), isEmpty);
      for (final button in tester.widgetList<AxonButton>(
        find.byType(AxonButton),
      )) {
        expect(
          tester.getSize(find.byWidget(button)).height,
          greaterThanOrEqualTo(44),
        );
      }

      await tester.tap(find.text('Open dialog'));
      await tester.pumpAndSettle();
      await expectLater(tester, meetsGuideline(textContrastGuideline));
      await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      expect(_duplicatedTooltips(tester), isEmpty);
      await tester.tap(find.text('Done'));
      await tester.pumpAndSettle();
      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
    }
    handle.dispose();
  });
}
