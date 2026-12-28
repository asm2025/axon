import 'package:axon/config/app_config.dart';
import 'package:axon/main.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart' show Size;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences_platform_interface/in_memory_shared_preferences_async.dart';
import 'package:shared_preferences_platform_interface/shared_preferences_async_platform_interface.dart';

import 'fakes/fake_axon_bridge.dart';

void useMemoryPreferences() {
  SharedPreferencesAsyncPlatform.instance =
      InMemorySharedPreferencesAsync.empty();
}

Future<void> pumpAxonApp(
  WidgetTester tester,
  FakeAxonBridge bridge, {
  AppEnv env = AppEnv.development,
  Size size = const Size(1280, 800),
  TargetPlatform platform = TargetPlatform.windows,
}) async {
  debugDefaultTargetPlatformOverride = platform;
  addTearDown(() => debugDefaultTargetPlatformOverride = null);
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        bridgeProvider.overrideWithValue(bridge),
        appConfigProvider.overrideWithValue(
          AppConfig(env: env, defaultApiBaseUrl: AppConfig.defaultUrlFor(env)),
        ),
      ],
      child: const AxonApp(),
    ),
  );
  await tester.pump();
  await tester.pumpAndSettle();
}
