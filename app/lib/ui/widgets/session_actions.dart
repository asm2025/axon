import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../bridge/error.dart';
import 'axon_dialog.dart';
import 'confirm_dialog.dart';

/// The outcome of a guarded call. It is neither ok nor an error when the session ended meanwhile or
/// the auth controller turned the error into a state change.
typedef ActionOutcome = ({ApiError? error, bool ok});

/// Runs the changes of a screen through the auth error gate, with or without a confirmation.
mixin SessionActions<W extends ConsumerStatefulWidget> on ConsumerState<W> {
  /// Runs [call] and drops its outcome when the session it was made in is over.
  Future<ActionOutcome> guarded(Future<void> Function() call) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    try {
      await call();
      if (!mounted || !controller.isCurrentSession(gen)) {
        return (error: null, ok: false);
      }
      return (error: null, ok: true);
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) {
        return (error: null, ok: false);
      }
      return (error: controller.handleError(error), ok: false);
    }
  }

  /// Asks for a confirmation, runs [call] through [guarded] and returns whether it succeeded.
  Future<bool> confirmed({
    required String title,
    required String description,
    required String confirmLabel,
    required String pendingLabel,
    String? confirmValue,
    String? confirmInputLabel,
    Widget Function(ApiError error)? errorExtraBuilder,
    required Future<void> Function() call,
  }) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    var ok = false;
    final result = await showAxonDialog<bool>(
      context: context,
      builder: (_) => AxonConfirmDialog(
        title: title,
        description: description,
        confirmLabel: confirmLabel,
        pendingLabel: pendingLabel,
        confirmValue: confirmValue,
        confirmInputLabel: confirmInputLabel,
        confirmInputPlaceholder: confirmValue,
        errorExtraBuilder: errorExtraBuilder,
        onConfirm: () async {
          final outcome = await guarded(call);
          ok = outcome.ok;
          return outcome.error;
        },
      ),
    );
    return result == true && ok && mounted && controller.isCurrentSession(gen);
  }
}
