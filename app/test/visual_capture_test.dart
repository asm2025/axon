import 'dart:io';
import 'dart:ui' show ImageByteFormat;

import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/main.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

Future<void> _loadFonts() async {
  Future<void> load(String family, List<String> assets) async {
    final loader = FontLoader(family);
    for (final asset in assets) {
      loader.addFont(rootBundle.load(asset));
    }
    await loader.load();
  }

  await load('Bricolage Grotesque', [
    'assets/fonts/BricolageGrotesque-SemiBold.ttf',
    'assets/fonts/BricolageGrotesque-Bold.ttf',
  ]);
  await load('Onest', [
    'assets/fonts/Onest-Regular.ttf',
    'assets/fonts/Onest-Medium.ttf',
  ]);
  await load('JetBrains Mono', [
    'assets/fonts/JetBrainsMono-Regular.ttf',
    'assets/fonts/JetBrainsMono-Medium.ttf',
    'assets/fonts/JetBrainsMono-SemiBold.ttf',
  ]);
  await load('packages/lucide_icons_flutter/Lucide', [
    'packages/lucide_icons_flutter/assets/lucide.ttf',
  ]);
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(_loadFonts);
  setUp(useMemoryPreferences);

  testWidgets('captures screens when AXON_CAPTURE_DIR is set', (tester) async {
    final dir = Platform.environment['AXON_CAPTURE_DIR'];
    if (dir == null || dir.isEmpty) {
      markTestSkipped('AXON_CAPTURE_DIR is not set');
      return;
    }
    Directory(dir).createSync(recursive: true);

    final scenarios = <String, FakeAxonBridge>{
      'sign-in': FakeAxonBridge(),
      'pending': FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          role: UserRole.member,
          status: UserStatus.pending,
          teams: [fakeTeam('t1', 'Alpha team')],
        ),
      'disabled': FakeAxonBridge()
        ..signedIn = true
        ..meError = const ApiError(
          kind: ApiErrorKind.problem,
          code: ErrorCode.accountDisabled,
          title: 'Account disabled',
          status: 403,
        ),
      'error': FakeAxonBridge()
        ..signedIn = true
        ..meError = const ApiError(
          kind: ApiErrorKind.storage,
          title: 'storage',
        ),
      'shell': FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe()
        ..usersPage = BridgeUserPage(
          items: const [],
          total: BigInt.from(3),
          page: BigInt.one,
          pageSize: BigInt.one,
        ),
    };

    for (final entry in scenarios.entries) {
      for (final size in [
        const Size(360, 800),
        const Size(768, 1024),
        const Size(1280, 800),
      ]) {
        for (final brightness in [Brightness.light, Brightness.dark]) {
          final captureKey = GlobalKey();
          tester.view.physicalSize = size;
          tester.view.devicePixelRatio = 1;
          await tester.pumpWidget(const SizedBox());
          await tester.pump();
          await tester.pumpWidget(
            ProviderScope(
              overrides: [
                bridgeProvider.overrideWithValue(entry.value),
                appConfigProvider.overrideWithValue(
                  const AppConfig(
                    env: AppEnv.development,
                    defaultApiBaseUrl: 'https://axongw.local:44410',
                  ),
                ),
              ],
              child: RepaintBoundary(key: captureKey, child: const AxonApp()),
            ),
          );
          for (var i = 0; i < 8; i++) {
            await tester.pump(const Duration(milliseconds: 50));
          }
          final container = ProviderScope.containerOf(
            tester.element(find.byType(AxonApp)),
          );
          await container
              .read(themeControllerProvider.notifier)
              .setMode(
                brightness == Brightness.dark
                    ? ThemeMode.dark
                    : ThemeMode.light,
              );
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 300));
          await tester.pump(const Duration(milliseconds: 200));
          final boundary =
              captureKey.currentContext!.findRenderObject()
                  as RenderRepaintBoundary;
          final bytes = await tester.runAsync(() async {
            final image = await boundary.toImage(pixelRatio: 1);
            final data = await image.toByteData(format: ImageByteFormat.png);
            image.dispose();
            return data;
          });
          if (bytes != null) {
            final name =
                '${entry.key}-${size.width.toInt()}-${brightness.name}.png';
            File('$dir/$name').writeAsBytesSync(bytes.buffer.asUint8List());
          }
        }
      }
    }
    tester.view.resetPhysicalSize();
    tester.view.resetDevicePixelRatio();
  });
}
