import 'dart:async';

import 'package:axon/auth/auth_controller.dart';
import 'package:axon/auth/auth_state.dart';
import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/providers/session_fetch.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/fake_axon_bridge.dart';

Future<void> _settle() async {
  for (var i = 0; i < 20; i++) {
    await Future<void>.delayed(Duration.zero);
  }
}

ProviderContainer _container(FakeAxonBridge bridge) {
  final container = ProviderContainer(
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
  );
  addTearDown(container.dispose);
  return container;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('session_fetch_resets_per_user_and_ignores_refresh_me', () async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(id: 'user-1')
      ..tokensValue = [
        const BridgeToken(
          id: 'tok-1',
          name: 'one',
          prefix: 'axk_one',
          createdAt: '2026-01-01T00:00:00Z',
        ),
        const BridgeToken(
          id: 'tok-2',
          name: 'two',
          prefix: 'axk_two',
          createdAt: '2026-01-01T00:00:00Z',
        ),
      ];
    final container = _container(bridge);
    container.listen(authControllerProvider, (_, _) {});
    final counter = FutureProvider.autoDispose<int>((ref) {
      return sessionFetch(ref, (bridge) async {
        final tokens = await bridge.tokens();
        return tokens.length;
      });
    });
    container.listen(counter, (_, _) {});
    await _settle();

    expect(await container.read(counter.future), 2);
    expect(bridge.calls.where((c) => c == 'tokens').length, 1);

    final controller = container.read(authControllerProvider.notifier);
    await controller.refreshMe();
    await _settle();
    expect(container.read(counter), const AsyncData<int>(2));
    expect(bridge.calls.where((c) => c == 'tokens').length, 1);

    await controller.signOut();
    await _settle();
    expect(container.read(authControllerProvider), isA<AuthUnauthenticated>());
    expect(container.read(counter), isA<AsyncLoading<int>>());
    expect(container.read(counter).asData, isNull);
    expect(bridge.calls.where((c) => c == 'tokens').length, 1);

    bridge.tokensValue = [
      for (var i = 0; i < 3; i++)
        BridgeToken(
          id: 'new-$i',
          name: 'n$i',
          prefix: 'axk_n$i',
          createdAt: '2026-01-01T00:00:00Z',
        ),
    ];
    bridge.meValue = fakeMe(id: 'user-2');
    await controller.signInWithApiKey('local-key');
    await _settle();
    expect(
      container.read(authControllerProvider),
      isA<AuthAuthenticated>(),
    );
    expect(await container.read(counter.future), 3);
    expect(bridge.calls.where((c) => c == 'tokens').length, 2);
  });

  test('session_fetch_drops_late_errors_and_calls_once_on_failure', () async {
    final lateBridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(id: 'user-1')
      ..tokensGate = Completer<void>()
      ..tokensError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.serviceUnavailable,
        title: 'unavailable',
        status: 503,
      );
    final late = _container(lateBridge);
    late.listen(authControllerProvider, (_, _) {});
    final lateCounter = FutureProvider.autoDispose<int>((ref) {
      return sessionFetch(ref, (bridge) async {
        final tokens = await bridge.tokens();
        return tokens.length;
      });
    });
    late.listen(lateCounter, (_, _) {});
    await _settle();
    expect(lateBridge.calls.where((c) => c == 'tokens').length, 1);

    final controller = late.read(authControllerProvider.notifier);
    await controller.signOut();
    await _settle();
    lateBridge.tokensGate!.complete();
    await _settle();
    expect(late.read(lateCounter), isA<AsyncLoading<int>>());
    final state = late.read(authControllerProvider);
    expect(state, isA<AuthUnauthenticated>());
    expect((state as AuthUnauthenticated).sessionEnded, isFalse);

    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(id: 'user-3')
      ..tokensError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.serviceUnavailable,
        title: 'unavailable',
        status: 503,
      );
    final container = _container(bridge);
    container.listen(authControllerProvider, (_, _) {});
    final counter = FutureProvider.autoDispose<int>((ref) {
      return sessionFetch(ref, (bridge) async {
        final tokens = await bridge.tokens();
        return tokens.length;
      });
    });
    container.listen(counter, (_, _) {});
    await _settle();
    await Future<void>.delayed(const Duration(milliseconds: 50));
    await _settle();
    final state2 = container.read(counter);
    expect(state2, isA<AsyncError<int>>());
    expect((state2 as AsyncError<int>).error, isA<ApiError>());
    expect(bridge.calls.where((c) => c == 'tokens').length, 1);
    expect(
      container.read(authControllerProvider),
      isA<AuthAuthenticated>(),
    );
  });
}
