import 'package:axon/bridge/api/types.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/services/rust_axon_bridge.dart';
import 'package:axon/services/window_title.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences_linux/shared_preferences_linux.dart';
import 'package:shared_preferences_windows/shared_preferences_windows.dart';

class _ThrowingStorage implements SecureStorage {
  @override
  Future<String?> read(String key) async {
    throw PlatformException(code: 'read_denied', message: 'no access');
  }

  @override
  Future<void> write(String key, String value) async {
    throw PlatformException(code: 'write_denied');
  }

  @override
  Future<void> delete(String key) async {
    throw PlatformException(code: 'delete_denied');
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('preferences_use_one_file_per_env', () {
    const development = AppConfig(
      env: AppEnv.development,
      defaultApiBaseUrl: 'https://axongw.local:44410',
    );
    const qa = AppConfig(
      env: AppEnv.qa,
      defaultApiBaseUrl: 'https://api.qa.axon.example',
    );
    final devWin = preferencesOptionsFor(development, TargetPlatform.windows);
    final qaWin = preferencesOptionsFor(qa, TargetPlatform.windows);
    expect(devWin, isA<SharedPreferencesWindowsOptions>());
    expect(qaWin, isA<SharedPreferencesWindowsOptions>());
    expect(
      (devWin as SharedPreferencesWindowsOptions).fileName,
      'preferences.development',
    );
    expect(
      (qaWin as SharedPreferencesWindowsOptions).fileName,
      'preferences.qa',
    );
    final devLinux = preferencesOptionsFor(development, TargetPlatform.linux);
    final qaLinux = preferencesOptionsFor(qa, TargetPlatform.linux);
    expect(devLinux, isA<SharedPreferencesLinuxOptions>());
    expect(
      (devLinux as SharedPreferencesLinuxOptions).fileName,
      'preferences.development',
    );
    expect(
      (qaLinux as SharedPreferencesLinuxOptions).fileName,
      'preferences.qa',
    );
  });

  test('window_title_calls_the_channel_on_desktop_only', () async {
    final calls = <MethodCall>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(windowTitleChannel, (call) async {
          calls.add(call);
          return null;
        });
    addTearDown(
      () => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(windowTitleChannel, null),
    );

    debugDefaultTargetPlatformOverride = TargetPlatform.windows;
    await setWindowTitle('axon (dev)');
    expect(calls.length, 1);
    expect(calls.first.method, 'setTitle');
    expect(calls.first.arguments, 'axon (dev)');

    calls.clear();
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    await setWindowTitle('axon');
    expect(calls, isEmpty);
    debugDefaultTargetPlatformOverride = null;
  });

  test('storage_callbacks_pass_platform_exceptions_to_the_bridge', () async {
    final callbacks = createStorageCallbacks(_ThrowingStorage());
    await expectLater(
      callbacks.getSecret('key'),
      throwsA(
        isA<PlatformException>().having((e) => e.code, 'code', 'read_denied'),
      ),
    );
    await expectLater(
      callbacks.setSecret('key', 'value'),
      throwsA(isA<PlatformException>()),
    );
    await expectLater(
      callbacks.deleteSecret('key'),
      throwsA(isA<PlatformException>()),
    );
  });

  test('bridge_launch_failure_reports_a_platform_error', () async {
    final bridge = RustAxonBridge(launcher: (_) async => false);
    await expectLater(
      bridge.openExternalUrl('https://idp.example/authorize'),
      throwsA(
        isA<PlatformException>().having(
          (e) => e.code,
          'code',
          'open_url_failed',
        ),
      ),
    );
  });

  test('local_sign_out_without_an_open_session_has_nothing_to_clear', () async {
    final result = await RustAxonBridge().signOutLocal();
    expect(result.wasSignedIn, isFalse);
    expect(result.revocation, BridgeRevocation.notApplicable);
    expect(result.endSessionUrl, isNull);
    expect(result.logoutPendingId, isNull);
  });
}
