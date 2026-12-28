import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../auth/auth_controller.dart';
import '../bridge/error.dart';
import '../services/axon_bridge.dart';

/// Turns off Riverpod's automatic retries: a failed load shows its problem once and waits for the
/// user to press Retry.
Duration? noProviderRetry(int retryCount, Object error) => null;

/// Runs a provider fetch in the scope of the signed-in user and through the auth error gate.
///
/// It watches [sessionUserIdProvider], so the provider resets when the user signs out or another
/// account signs in, and it does not refetch when `refreshMe()` replaces the auth state. While
/// signed out the returned future never completes, so no call is made. Errors that arrive after
/// the session ended, or that the auth controller turns into a state change, are dropped the same
/// way; every other error is thrown as its [ApiError].
Future<T> sessionFetch<T>(
  Ref ref,
  Future<T> Function(AxonBridge bridge) call,
) async {
  final userId = ref.watch(sessionUserIdProvider);
  if (userId == null) {
    return Completer<T>().future;
  }
  final controller = ref.read(authControllerProvider.notifier);
  final generation = controller.sessionGeneration;
  try {
    return await call(ref.read(bridgeProvider));
  } catch (error) {
    if (!ref.mounted || !controller.isCurrentSession(generation)) {
      return Completer<T>().future;
    }
    final api = controller.handleError(error);
    if (api == null) return Completer<T>().future;
    throw api;
  }
}

extension FirstLoad<T> on AsyncValue<T> {
  /// Whether there is nothing to show yet. While data of the same session is refetched the screen
  /// keeps it; `hasValue` would also keep the data of the previous user.
  bool get isFirstLoad => isLoading && asData == null;
}
