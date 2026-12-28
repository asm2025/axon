import 'dart:ui' show PointerDeviceKind;

import 'package:axon/bridge/api/types.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/main.dart';
import 'package:axon/ui/screens/placeholders.dart';
import 'package:axon/ui/screens/sign_in_screen.dart';
import 'package:axon/ui/shell/rail.dart';
import 'package:axon/ui/shell/sidebar.dart';
import 'package:axon/ui/shell/sidebar_controller.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/widgets/axon_logo.dart';
import 'package:axon/ui/widgets/status_badge.dart';
import 'package:axon/ui/widgets/theme_switcher.dart';
import 'package:material_ui/material_ui.dart';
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
      expect(find.byType(ProfilePlaceholder), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('user-card')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Sign out'));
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
    expect(find.byTooltip('Home'), findsWidgets);
    expect(find.byTooltip('Tokens'), findsWidgets);
    expect(find.byTooltip('Teams'), findsWidgets);
    expect(find.byTooltip('Users'), findsWidgets);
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
    expect(find.byType(HomePlaceholder), findsOneWidget);
    final context = tester.element(find.byType(HomePlaceholder));
    GoRouter.of(context).go('/admin/users');
    await tester.pumpAndSettle();
    expect(find.byType(HomePlaceholder), findsOneWidget);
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
      expect(find.byType(TokensPlaceholder), findsOneWidget);
      expect(selectedLabel('Tokens'), isTrue);
      expect(selectedLabel('Home'), isFalse);

      final context = tester.element(find.byType(TokensPlaceholder));
      GoRouter.of(context).go('/');
      await tester.pumpAndSettle();
      final tokensFocus = tester.widget<Focus>(
        find.byKey(const ValueKey('nav-/tokens')),
      );
      tokensFocus.focusNode!.requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      expect(find.byType(TokensPlaceholder), findsOneWidget);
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
}
