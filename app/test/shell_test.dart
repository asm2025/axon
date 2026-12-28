import 'dart:ui' show PointerDeviceKind;

import 'package:axon/bridge/api/types.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/l10n/generated/app_localizations.dart';
import 'package:axon/main.dart';
import 'package:axon/providers/session_fetch.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/ui/screens/home_screen.dart';
import 'package:axon/ui/screens/placeholders.dart';
import 'package:axon/ui/screens/profile_screen.dart';
import 'package:axon/ui/screens/tokens_screen.dart';
import 'package:axon/ui/screens/sign_in_screen.dart';
import 'package:axon/ui/shell/app_shell.dart';
import 'package:axon/ui/shell/rail.dart';
import 'package:axon/ui/shell/shell_page.dart';
import 'package:axon/ui/shell/sidebar.dart';
import 'package:axon/ui/shell/sidebar_controller.dart';
import 'package:axon/ui/theme/axon_theme.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/theme/tokens.g.dart';
import 'package:axon/ui/widgets/axon_logo.dart';
import 'package:axon/ui/widgets/status_badge.dart';
import 'package:axon/ui/widgets/theme_switcher.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

FakeAxonBridge _bridge({UserRole role = UserRole.admin, int pending = 0}) =>
    FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(role: role)
      ..usersPage = BridgeUserPage(
        items: const [],
        total: BigInt.from(pending),
        page: BigInt.one,
        pageSize: BigInt.one,
      );

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(useMemoryPreferences);

  testWidgets(
    'desktop_sidebar_shows_primary_nav_admin_users_badge_and_no_audit',
    (tester) async {
      await pumpAxonApp(tester, _bridge(role: UserRole.admin, pending: 3));
      expect(find.text('Home'), findsWidgets);
      expect(find.text('Tokens'), findsOneWidget);
      expect(find.text('Teams'), findsOneWidget);
      expect(find.text('Users'), findsOneWidget);
      expect(find.text('3'), findsOneWidget);
      expect(find.text('Audit'), findsNothing);

      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
      await pumpAxonApp(tester, _bridge(role: UserRole.member));
      expect(find.text('Users'), findsNothing);
      expect(find.text('Admin'), findsNothing);
    },
  );

  testWidgets('desktop_sidebar_pins_unpins_and_resizes', (tester) async {
    await pumpAxonApp(tester, _bridge());
    expect(find.byType(SidebarContent), findsOneWidget);
    final container = ProviderScope.containerOf(
      tester.element(find.byType(SidebarContent)),
    );
    expect(container.read(sidebarLayoutProvider).width, 248);

    final handle = find.byKey(const ValueKey('sidebar-resize-handle'));
    expect(handle, findsOneWidget);
    await tester.drag(handle, const Offset(400, 0));
    await tester.pumpAndSettle();
    expect(container.read(sidebarLayoutProvider).width, 480);
    await tester.drag(handle, const Offset(-500, 0));
    await tester.pumpAndSettle();
    expect(container.read(sidebarLayoutProvider).width, 200);
    await tester.tap(handle);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    await tester.pumpAndSettle();
    expect(container.read(sidebarLayoutProvider).width, 208);
    await tester.tap(handle);
    await tester.pump();
    await tester.tap(handle);
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pumpAndSettle();
    expect(container.read(sidebarLayoutProvider).width, 248);

    await tester.tap(find.byKey(const ValueKey('sidebar-pin')));
    await tester.pumpAndSettle();
    expect(find.byType(SidebarContent), findsNothing);
    expect(find.byKey(const ValueKey('open-sidebar')), findsOneWidget);
  });

  testWidgets('unpinned_sidebar_opens_from_the_left_screen_edge', (
    tester,
  ) async {
    await pumpAxonApp(tester, _bridge());
    await tester.tap(find.byKey(const ValueKey('sidebar-pin')));
    await tester.pumpAndSettle();
    expect(find.byType(SidebarContent), findsNothing);

    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: const Offset(2, 400));
    await mouse.moveTo(const Offset(3, 400));
    await tester.pumpAndSettle();
    expect(find.byType(SidebarContent), findsOneWidget);

    await mouse.moveTo(const Offset(600, 400));
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
    expect(find.byType(SidebarContent), findsNothing);

    await mouse.moveTo(const Offset(600, 500));
    await mouse.moveTo(const Offset(2, 400));
    await mouse.moveTo(const Offset(3, 400));
    await tester.pumpAndSettle();
    expect(find.byType(SidebarContent), findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byType(SidebarContent), findsNothing);
  });

  testWidgets(
    'desktop_user_card_opens_account_menu_with_profile_and_sign_out',
    (tester) async {
      final bridge = _bridge();
      await pumpAxonApp(tester, bridge);
      await tester.tap(find.byKey(const ValueKey('user-card')));
      await tester.pumpAndSettle();
      expect(find.text('Profile'), findsWidgets);
      expect(find.text('Sign out'), findsOneWidget);
      await tester.tap(find.text('Profile').last);
      await tester.pumpAndSettle();
      expect(find.byType(ProfileScreen), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('user-card')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Sign out').last);
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('signOut:'));
      expect(find.byType(SignInScreen), findsOneWidget);
    },
  );

  testWidgets('tablet_shows_64px_rail_with_tooltips', (tester) async {
    await pumpAxonApp(
      tester,
      _bridge(),
      env: AppEnv.production,
      size: const Size(768, 1024),
    );
    expect(find.byType(SidebarRail), findsOneWidget);
    expect(tester.getSize(find.byType(SidebarRail)).width, 64);
    expect(find.byType(AxonMark), findsWidgets);
    Finder tooltipMessage(String message) => find.byWidgetPredicate(
      (widget) => widget is Tooltip && widget.message == message,
    );
    expect(tooltipMessage('Home'), findsOneWidget);
    expect(tooltipMessage('Tokens'), findsOneWidget);
    expect(tooltipMessage('Teams'), findsOneWidget);
    expect(tooltipMessage('Users'), findsOneWidget);
    expect(find.byType(AxonEnvMark), findsOneWidget);
    expect(find.byType(ThemeSwitcher), findsOneWidget);
  });

  testWidgets('phone_shows_bottom_nav_and_more_sheet_with_44px_targets', (
    tester,
  ) async {
    await pumpAxonApp(tester, _bridge(pending: 2), size: const Size(360, 800));
    expect(find.byType(AxonMark), findsOneWidget);
    expect(find.byType(AxonEnvChip), findsOneWidget);
    expect(find.text('Home'), findsWidgets);
    expect(find.text('Tokens'), findsOneWidget);
    expect(find.text('Teams'), findsOneWidget);
    expect(find.text('More'), findsOneWidget);
    final moreTab = find
        .ancestor(of: find.text('More'), matching: find.byType(InkWell))
        .first;
    expect(tester.getSize(moreTab).height, greaterThanOrEqualTo(44));

    await tester.tap(find.text('More'));
    await tester.pumpAndSettle();
    expect(find.text('Users'), findsOneWidget);
    expect(find.text('2'), findsOneWidget);
    expect(find.text('Profile'), findsOneWidget);
    expect(find.text('Sign out'), findsOneWidget);
    expect(find.text('System'), findsOneWidget);
    expect(find.text('Light'), findsOneWidget);
    expect(find.text('Dark'), findsOneWidget);
    final sheet = tester.widget<BottomSheet>(find.byType(BottomSheet));
    final shape = sheet.shape as RoundedRectangleBorder;
    expect((shape.borderRadius as BorderRadius).topLeft.x, 16);
    final row = find
        .ancestor(of: find.text('Profile'), matching: find.byType(InkWell))
        .first;
    expect(tester.getSize(row).height, greaterThanOrEqualTo(44));
  });

  testWidgets('non_admin_redirects_from_admin_users', (tester) async {
    await pumpAxonApp(tester, _bridge(role: UserRole.member));
    expect(find.byType(HomeScreen), findsOneWidget);
    final context = tester.element(find.byType(HomeScreen));
    GoRouter.of(context).go('/admin/users');
    await tester.pumpAndSettle();
    expect(find.byType(HomeScreen), findsOneWidget);
    expect(find.byType(UsersPlaceholder), findsNothing);
  });

  testWidgets(
    'active_nav_item_is_selected_in_semantics_and_navigation_works_by_keyboard',
    (tester) async {
      final handle = tester.ensureSemantics();
      await pumpAxonApp(tester, _bridge());
      bool selectedLabel(String label) => find
          .byWidgetPredicate(
            (w) =>
                w is Semantics &&
                w.properties.label == label &&
                w.properties.selected == true,
          )
          .evaluate()
          .isNotEmpty;
      expect(selectedLabel('Home'), isTrue);
      expect(selectedLabel('Tokens'), isFalse);

      await tester.tap(find.text('Tokens'));
      await tester.pumpAndSettle();
      expect(find.byType(TokensScreen), findsOneWidget);
      expect(selectedLabel('Tokens'), isTrue);
      expect(selectedLabel('Home'), isFalse);

      final context = tester.element(find.byType(TokensScreen));
      GoRouter.of(context).go('/');
      await tester.pumpAndSettle();
      final tokensFocus = tester.widget<Focus>(
        find.byKey(const ValueKey('nav-/tokens')),
      );
      tokensFocus.focusNode!.requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      expect(find.byType(TokensScreen), findsOneWidget);
      handle.dispose();
    },
  );

  testWidgets('shell_meets_accessibility_guidelines_in_both_themes', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    for (final size in [
      const Size(1280, 800),
      const Size(768, 1024),
      const Size(360, 800),
    ]) {
      await pumpAxonApp(tester, _bridge(), size: size);
      final container = ProviderScope.containerOf(
        tester.element(find.byType(AxonApp)),
      );
      for (final mode in [ThemeMode.light, ThemeMode.dark]) {
        await container.read(themeControllerProvider.notifier).setMode(mode);
        await tester.pumpAndSettle();
        await expectLater(tester, meetsGuideline(textContrastGuideline));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      }
      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
    }
    handle.dispose();
  });

  /// Switches the theme both ways and checks the open popup's surface and [labels] each time.
  Future<void> expectPopupFollowsTheme(
    WidgetTester tester, {
    required Finder popup,
    required List<String> labels,
  }) async {
    final container = ProviderScope.containerOf(
      tester.element(find.byType(AxonApp)),
    );
    for (final (mode, tokens) in [
      (ThemeMode.light, AxonThemeTokens.light),
      (ThemeMode.dark, AxonThemeTokens.dark),
      (ThemeMode.light, AxonThemeTokens.light),
    ]) {
      await container.read(themeControllerProvider.notifier).setMode(mode);
      await tester.pumpAndSettle();
      final surface = tester.widget<Material>(
        find
            .ancestor(
              of: find.descendant(of: popup, matching: find.text(labels.first)),
              matching: find.byWidgetPredicate(
                (widget) =>
                    widget is Material && widget.color != Colors.transparent,
              ),
            )
            .first,
      );
      expect(surface.color, tokens.surface, reason: '$mode surface');
      for (final label in labels) {
        final text = tester.widget<Text>(
          find.descendant(of: popup, matching: find.text(label)),
        );
        expect(text.style!.color, tokens.ink, reason: '$mode $label');
      }
      for (final divider in tester.widgetList<Divider>(
        find.descendant(of: popup, matching: find.byType(Divider)),
      )) {
        expect(divider.color ?? tokens.line, tokens.line, reason: '$mode line');
      }
      await expectLater(tester, meetsGuideline(textContrastGuideline));
    }
  }

  testWidgets('open_more_sheet_follows_a_theme_change', (tester) async {
    final handle = tester.ensureSemantics();
    await pumpAxonApp(tester, _bridge(), size: const Size(360, 800));
    await tester.tap(find.text('More'));
    await tester.pumpAndSettle();
    await expectPopupFollowsTheme(
      tester,
      popup: find.byType(BottomSheet),
      labels: ['More', 'Users', 'Profile', 'Sign out'],
    );
    handle.dispose();
  });

  testWidgets('open_account_menu_follows_a_theme_change', (tester) async {
    final handle = tester.ensureSemantics();
    await pumpAxonApp(tester, _bridge());
    await tester.tap(find.byKey(const ValueKey('user-card')));
    await tester.pumpAndSettle();
    await expectPopupFollowsTheme(
      tester,
      popup: find
          .ancestor(
            of: find.text('Sign out'),
            matching: find.byType(SingleChildScrollView),
          )
          .first,
      labels: ['Profile', 'Sign out'],
    );
    handle.dispose();
  });

  testWidgets('touch_shell_targets_meet_44px_on_android_phone_and_tablet', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    await pumpAxonApp(
      tester,
      _bridge(),
      size: const Size(360, 800),
      platform: TargetPlatform.android,
    );
    await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
    await tester.tap(find.text('More'));
    await tester.pumpAndSettle();
    await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();

    await pumpAxonApp(
      tester,
      _bridge(),
      size: const Size(768, 1024),
      platform: TargetPlatform.android,
    );
    await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
    expect(
      tester.getSize(find.byKey(const ValueKey('nav-/'))).height,
      greaterThanOrEqualTo(44),
    );
    handle.dispose();
  });

  /// Tabs [count] times and checks that each focused control shows one ring around itself.
  Future<Set<FocusNode>> tabThrough(WidgetTester tester, int count) async {
    final visited = <FocusNode>{};
    for (var i = 0; i < count; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pumpAndSettle();
      final node = FocusManager.instance.primaryFocus!;
      if (node is FocusScopeNode) continue;
      visited.add(node);
      final onHandle =
          node.context!.findAncestorWidgetOfExactType<SidebarResizeHandle>() !=
          null;
      if (onHandle) {
        expect(visibleFocusRings(), findsNothing);
        continue;
      }
      expect(visibleFocusRings(), findsOneWidget, reason: '$node');
      final ring = tester.getRect(visibleFocusRings());
      expect(ring.inflate(1).contains(node.rect.center), isTrue);
    }
    return visited;
  }

  testWidgets('keyboard_focus_shows_a_ring_on_every_shell_control', (
    tester,
  ) async {
    await pumpAxonApp(tester, _bridge());
    // Four links, the user card, the pin button, the resize handle and three theme buttons.
    expect(await tabThrough(tester, 30), hasLength(13));

    await pumpAxonApp(tester, _bridge(), size: const Size(768, 1024));
    // Four links, the user card and three theme buttons.
    expect(await tabThrough(tester, 30), hasLength(11));

    await pumpAxonApp(tester, _bridge(), size: const Size(360, 800));
    expect(await tabThrough(tester, 20), hasLength(7));
    await tester.tap(find.text('More'));
    await tester.pumpAndSettle();
    // Close, Users, Profile, three theme buttons and Sign out.
    expect(await tabThrough(tester, 16), hasLength(7));
  });

  testWidgets('keyboard_focus_shows_a_ring_in_the_account_menu', (
    tester,
  ) async {
    await pumpAxonApp(tester, _bridge());
    await tester.tap(find.byKey(const ValueKey('user-card')));
    await tester.pumpAndSettle();
    expect(await tabThrough(tester, 4), hasLength(2));
  });

  testWidgets('touch_focus_shows_no_ring', (tester) async {
    await pumpAxonApp(tester, _bridge(), platform: TargetPlatform.android);
    FocusManager.instance.highlightStrategy =
        FocusHighlightStrategy.alwaysTouch;
    addTearDown(
      () => FocusManager.instance.highlightStrategy =
          FocusHighlightStrategy.automatic,
    );
    tester
        .widget<Focus>(find.byKey(const ValueKey('nav-/tokens')))
        .focusNode!
        .requestFocus();
    await tester.pumpAndSettle();
    expect(visibleFocusRings(), findsNothing);
  });

  testWidgets('controls_have_one_semantics_label', (tester) async {
    final handle = tester.ensureSemantics();
    List<String> duplicatedTooltips() {
      final hits = <String>[];
      bool visit(SemanticsNode node) {
        if (node.label.isNotEmpty && node.tooltip.isNotEmpty) {
          hits.add('${node.label} / ${node.tooltip}');
        }
        node.visitChildren(visit);
        return true;
      }

      visit(
        tester
            .binding
            .renderViews
            .first
            .owner!
            .semanticsOwner!
            .rootSemanticsNode!,
      );
      return hits;
    }

    await pumpAxonApp(tester, _bridge(pending: 2));
    expect(
      semanticsLabels(tester),
      containsAll([
        'Tokens',
        'Teams',
        'Users, 2 pending',
        'Alice Admin, account menu',
        'System',
        'Light',
        'Dark',
      ]),
    );
    expect(duplicatedTooltips(), isEmpty);

    await pumpAxonApp(tester, _bridge(pending: 2), size: const Size(768, 1024));
    expect(duplicatedTooltips(), isEmpty);

    await pumpAxonApp(tester, _bridge(pending: 2), size: const Size(360, 800));
    expect(
      semanticsLabels(tester),
      containsAll(['Home', 'Tokens', 'Teams', 'More']),
    );
    expect(duplicatedTooltips(), isEmpty);
    await tester.tap(find.text('More'));
    await tester.pumpAndSettle();
    expect(
      semanticsLabels(tester),
      containsAll([
        'Users, 2 pending',
        'Profile',
        'System',
        'Light',
        'Dark',
        'Sign out',
      ]),
    );
    expect(duplicatedTooltips(), isEmpty);
    await tester.pumpWidget(const SizedBox());
    await pumpAxonApp(tester, FakeAxonBridge());
    expect(semanticsLabels(tester), containsAll(['Change', 'Sign in']));
    expect(duplicatedTooltips(), isEmpty);
    handle.dispose();
  });

  testWidgets('tab_visits_the_whole_sidebar_before_the_workspace', (
    tester,
  ) async {
    await pumpAxonApp(tester, _bridge());
    final parts = <String>[];
    for (var i = 0; i < 10; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pumpAndSettle();
      final context = FocusManager.instance.primaryFocus!.context!;
      if (context.findAncestorWidgetOfExactType<SidebarContent>() != null) {
        parts.add('sidebar');
      } else if (context.findAncestorWidgetOfExactType<ThemeSwitcher>() !=
          null) {
        parts.add('theme');
      } else {
        parts.add('handle');
      }
    }
    expect(parts, [
      for (var i = 0; i < 6; i++) 'sidebar',
      'handle',
      for (var i = 0; i < 3; i++) 'theme',
    ]);
  });

  testWidgets('shell_pages_scroll_and_change_height_without_overflow', (
    tester,
  ) async {
    for (final width in [360.0, 768.0, 1280.0]) {
      final bridge = _bridge();
      final router = GoRouter(
        initialLocation: '/tall',
        routes: [
          ShellRoute(
            builder: (context, state, child) =>
                AppShell(location: state.uri.path, child: child),
            routes: [
              GoRoute(
                path: '/tall',
                builder: (context, state) => const ShellPage(
                  child: SizedBox(
                    key: ValueKey('tall'),
                    height: 3000,
                    width: double.infinity,
                  ),
                ),
              ),
              GoRoute(
                path: '/short',
                builder: (context, state) => const ShellPage(
                  child: SizedBox(
                    key: ValueKey('short'),
                    height: 200,
                    width: double.infinity,
                  ),
                ),
              ),
            ],
          ),
        ],
      );
      addTearDown(router.dispose);
      tester.view.physicalSize = Size(width, 800);
      tester.view.devicePixelRatio = 1;
      await tester.pumpWidget(
        ProviderScope(
          retry: noProviderRetry,
          overrides: [
            bridgeProvider.overrideWithValue(bridge),
            appConfigProvider.overrideWithValue(
              const AppConfig(
                env: AppEnv.development,
                defaultApiBaseUrl: 'https://axongw.local:44410',
              ),
            ),
          ],
          child: MaterialApp.router(
            theme: buildAxonTheme(Brightness.light),
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            routerConfig: router,
          ),
        ),
      );
      await tester.pump();
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('tall')), findsOneWidget);

      final scrollable = find
          .ancestor(
            of: find.byKey(const ValueKey('tall')),
            matching: find.byType(SingleChildScrollView),
          )
          .first;
      await tester.drag(scrollable, const Offset(0, -2000));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);

      router.go('/short');
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('short')), findsOneWidget);
      expect(tester.takeException(), isNull);

      router.go('/tall');
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('tall')), findsOneWidget);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
    }
    tester.view.resetPhysicalSize();
    tester.view.resetDevicePixelRatio();
  });
}
