import 'package:axon/auth/auth_controller.dart';
import 'package:axon/auth/auth_state.dart';
import 'package:axon/bridge/api/types.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/main.dart';
import 'package:axon/providers/session_fetch.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/services/rust_axon_bridge.dart';
import 'package:axon/ui/screens/sign_in_screen.dart';
import 'package:axon/ui/shell/app_shell.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

/// A freshly booted Android emulator can take most of a minute to draw the first screens.
const _screenTimeout = Duration(seconds: 90);

/// Pumps until [finder] matches. Fails at once on a bootstrap error, and names the authentication
/// state when [_screenTimeout] elapses.
Future<void> _pumpUntilFound(
  WidgetTester tester,
  FinderBase<Element> finder,
) async {
  final container = ProviderScope.containerOf(
    tester.element(find.byType(AxonApp)),
  );
  final elapsed = Stopwatch()..start();
  while (finder.evaluate().isEmpty) {
    final state = container.read(authControllerProvider);
    if (state is AuthBootstrapError) {
      fail('bootstrap failed: ${state.error.kind.name}: ${state.error.title}');
    }
    if (elapsed.elapsed > _screenTimeout) {
      fail('no expected screen after $_screenTimeout in ${state.runtimeType}');
    }
    await tester.pump(const Duration(milliseconds: 500));
  }
}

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
        retry: noProviderRetry,
        overrides: [
          bridgeProvider.overrideWithValue(bridge),
          appConfigProvider.overrideWithValue(config),
        ],
        child: const AxonApp(),
      ),
    );
    await _pumpUntilFound(
      tester,
      find.byWidgetPredicate(
        (widget) => widget is SignInScreen || widget is AppShell,
      ),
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
      await _pumpUntilFound(tester, find.byType(AppShell));
    }
  });
}
