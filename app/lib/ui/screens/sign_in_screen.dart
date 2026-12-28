import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../bridge/api/types.dart';
import '../../bridge/error.dart';
import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/axon_input.dart';
import '../widgets/axon_logo.dart';
import '../widgets/problem_alert.dart';
import 'status_layout.dart';

Future<void> showChangeServerDialog(BuildContext context, WidgetRef ref) async {
  await showDialog<void>(
    context: context,
    builder: (_) => const _ChangeServerDialog(),
  );
}

class _ChangeServerDialog extends ConsumerStatefulWidget {
  const _ChangeServerDialog();

  @override
  ConsumerState<_ChangeServerDialog> createState() =>
      _ChangeServerDialogState();
}

class _ChangeServerDialogState extends ConsumerState<_ChangeServerDialog> {
  late final TextEditingController _controller;
  String? _errorText;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    _controller = TextEditingController(
      text: ref.read(authControllerProvider.notifier).serverUrl,
    );
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    return AlertDialog(
      title: Text(l10n.authServerDialogTitle),
      content: SizedBox(
        width: 380,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              l10n.authServerDialogDescription,
              style: AxonTypography.body.copyWith(color: tokens.inkMuted),
            ),
            const SizedBox(height: AxonSpacing.space4),
            AxonTextField(
              label: l10n.authServerUrl,
              controller: _controller,
              placeholder: l10n.authServerPlaceholder,
              error: _errorText,
            ),
          ],
        ),
      ),
      actions: [
        AxonButton(
          label: l10n.commonCancel,
          variant: AxonButtonVariant.ghost,
          onPressed: () => Navigator.of(context).pop(),
        ),
        AxonButton(
          label: _saving ? l10n.commonSaving : l10n.commonSave,
          onPressed: _saving
              ? null
              : () async {
                  setState(() {
                    _saving = true;
                    _errorText = null;
                  });
                  final failure = await ref
                      .read(authControllerProvider.notifier)
                      .changeServer(_controller.text.trim());
                  if (!context.mounted) return;
                  if (failure == null) {
                    Navigator.of(context).pop();
                    return;
                  }
                  setState(() {
                    _saving = false;
                    _errorText = switch (failure.kind) {
                      ApiErrorKind.invalidUrl || ApiErrorKind.storage =>
                        apiErrorKindText(l10n, failure.kind),
                      _ => l10n.authServerUnreachable,
                    };
                  });
                },
        ),
      ],
    );
  }
}

class SignInScreen extends ConsumerStatefulWidget {
  const SignInScreen({super.key});

  @override
  ConsumerState<SignInScreen> createState() => _SignInScreenState();
}

class _SignInScreenState extends ConsumerState<SignInScreen> {
  final _keyController = TextEditingController();
  bool _submitting = false;
  ApiError? _keyProblem;

  @override
  void dispose() {
    _keyController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final state = ref.watch(authControllerProvider);
    final controller = ref.watch(authControllerProvider.notifier);
    final authConfig = controller.authConfig;
    final mode = authConfig?.mode ?? AuthMode.unknown;

    if (state is AuthSigningIn || state is AuthSigningOut) {
      final signingOut = state is AuthSigningOut;
      final canCancel = switch (state) {
        AuthSigningIn(:final canCancel) ||
        AuthSigningOut(:final canCancel) => canCancel,
        _ => false,
      };
      return StatusLayout(
        logo: false,
        child: Column(
          children: [
            const AxonLockup(height: 56),
            const SizedBox(height: AxonSpacing.space5),
            Text(
              signingOut ? l10n.authSigningOut : l10n.authSigningIn,
              style: AxonTypography.body.copyWith(color: tokens.inkMuted),
            ),
            if (canCancel) ...[
              const SizedBox(height: AxonSpacing.space4),
              AxonButton(
                label: l10n.commonCancel,
                variant: AxonButtonVariant.secondary,
                onPressed: () => signingOut
                    ? controller.cancelSignOut()
                    : controller.cancelSignIn(),
              ),
            ],
          ],
        ),
      );
    }

    return StatusLayout(
      logo: false,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Center(child: const AxonLockup(height: 56)),
          const SizedBox(height: AxonSpacing.space4),
          Row(
            children: [
              Text(
                l10n.authServerUrl,
                style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
              ),
              const SizedBox(width: AxonSpacing.space2),
              Expanded(
                child: Text(
                  controller.serverUrl,
                  style: tabularNumbers(AxonTypography.labelMono)
                      .copyWith(color: tokens.ink),
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              AxonButton(
                label: l10n.authChangeServer,
                variant: AxonButtonVariant.ghost,
                small: true,
                onPressed: () => showChangeServerDialog(context, ref),
              ),
            ],
          ),
          const SizedBox(height: AxonSpacing.space5),
          if (state is AuthUnauthenticated && state.sessionEnded) ...[
            ProblemAlert(l10n: l10n, code: ErrorCode.unauthenticated),
            const SizedBox(height: AxonSpacing.space4),
          ] else if (state is AuthUnauthenticated && state.error != null) ...[
            ProblemAlert.fromApi(l10n, state.error!),
            const SizedBox(height: AxonSpacing.space4),
          ],
          if (state is AuthUnauthenticated && state.inviteDropped) ...[
            Semantics(
              liveRegion: true,
              child: Text(
                l10n.authInviteDropped,
                style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
              ),
            ),
            const SizedBox(height: AxonSpacing.space4),
          ],
          if (mode == AuthMode.oidc) ...[
            Text(
              l10n.authSignInOidcBody,
              textAlign: TextAlign.center,
              style: AxonTypography.body.copyWith(color: tokens.inkMuted),
            ),
            const SizedBox(height: AxonSpacing.space5),
            AxonButton(
              label: l10n.authSignInButton,
              expand: true,
              onPressed: () => controller.signInOidc(),
            ),
          ] else if (mode == AuthMode.apiKey) ...[
            Form(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  AxonTextField(
                    label: l10n.authApiKeyLabel,
                    controller: _keyController,
                    obscureText: true,
                    placeholder: l10n.authApiKeyPlaceholder,
                    helper: l10n.authApiKeyHelp,
                    leadingIcon: const Icon(LucideIcons.lock),
                  ),
                  if (_keyProblem != null) ...[
                    const SizedBox(height: AxonSpacing.space3),
                    ProblemAlert.fromApi(
                      l10n,
                      _keyProblem!,
                      wrongApiKey: true,
                      title: _keyProblem!.code == ErrorCode.unauthenticated
                          ? l10n.errorsWrongApiKey
                          : null,
                    ),
                  ],
                  const SizedBox(height: AxonSpacing.space4),
                  AxonButton(
                    label: _submitting
                        ? l10n.authSigningIn
                        : l10n.authSignInButton,
                    expand: true,
                    onPressed: _submitting
                        ? null
                        : () async {
                            setState(() {
                              _submitting = true;
                              _keyProblem = null;
                            });
                            final failure = await controller.signInWithApiKey(
                              _keyController.text,
                            );
                            if (!mounted) return;
                            setState(() {
                              _submitting = false;
                              _keyProblem = failure;
                            });
                          },
                  ),
                ],
              ),
            ),
          ] else
            Text(
              l10n.authUnsupportedMode,
              textAlign: TextAlign.center,
              style: AxonTypography.body.copyWith(color: tokens.inkMuted),
            ),
        ],
      ),
    );
  }
}
