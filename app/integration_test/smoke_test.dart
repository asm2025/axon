import 'package:axon/bridge/api/types.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/main.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/services/rust_axon_bridge.dart';
import 'package:axon/ui/screens/sign_in_screen.dart';
import 'package:axon/ui/shell/app_shell.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

/// Opt-in smoke flow against the development stack. Run with:
/// `flutter test integration_test/smoke_test.dart -d windows --dart-define-from-file=config/development.json`
/// Pass `--dart-define=AXON_TEST_API_KEY=...` to sign in end-to-end in `api_key` mode.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('boots against the development server and shows sign-in', (
    tester,
  ) async {
    final config = AppConfig.fromEnvironment();
    final bridge = RustAxonBridge();
    await bridge.init();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          bridgeProvider.overrideWithValue(bridge),
          appConfigProvider.overrideWithValue(config),
        ],
        child: const AxonApp(),
      ),
    );
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 500));
      if (find.byType(SignInScreen).evaluate().isNotEmpty ||
          find.byType(AppShell).evaluate().isNotEmpty) {
        break;
      }
    }
    expect(
      find.byType(SignInScreen).evaluate().isNotEmpty ||
          find.byType(AppShell).evaluate().isNotEmpty,
      isTrue,
    );
    if (find.byType(SignInScreen).evaluate().isNotEmpty) {
      expect(find.text(config.defaultApiBaseUrl), findsOneWidget);
    }

    const apiKey = String.fromEnvironment('AXON_TEST_API_KEY');
    if (apiKey.isNotEmpty &&
        find.byType(SignInScreen).evaluate().isNotEmpty &&
        (await bridge.authConfig()).mode == AuthMode.apiKey) {
      await tester.enterText(find.byType(TextField), apiKey);
      await tester.tap(find.text('Sign in'));
      for (var i = 0; i < 20 && find.byType(AppShell).evaluate().isEmpty; i++) {
        await tester.pump(const Duration(milliseconds: 500));
      }
      expect(find.byType(AppShell), findsOneWidget);
    }
  });
}
