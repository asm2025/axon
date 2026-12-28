import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../bridge/error.dart';
import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/problem_alert.dart';
import '../widgets/redeem_invite_dialog.dart';
import 'status_layout.dart';

class PendingScreen extends ConsumerStatefulWidget {
  const PendingScreen({super.key, this.joinedTeam});

  /// The team the user joined on the invite screen just before this one opened.
  final String? joinedTeam;

  @override
  ConsumerState<PendingScreen> createState() => _PendingScreenState();
}

class _PendingScreenState extends ConsumerState<PendingScreen> {
  bool _refreshing = false;
  bool _stillPending = false;
  ApiError? _problem;
  String? _joinedTeam;

  @override
  void initState() {
    super.initState();
    final joined = widget.joinedTeam;
    if (joined == null || joined.isEmpty) return;
    _joinedTeam = joined;
    unawaited(_refreshAfterJoin());
  }

  Future<void> _refreshAfterJoin() async {
    final result = await ref.read(authControllerProvider.notifier).refreshMe();
    if (!mounted || result.error == null) return;
    setState(() => _problem = result.error);
  }

  Future<void> _check() async {
    setState(() {
      _refreshing = true;
      _stillPending = false;
      _problem = null;
    });
    final result = await ref.read(authControllerProvider.notifier).refreshMe();
    if (!mounted) return;
    setState(() {
      _refreshing = false;
      _stillPending = result.stillPending;
      _problem = result.error;
    });
  }

  Future<void> _openInviteDialog() async {
    final joined = await showRedeemInviteDialog(context, ref);
    if (!mounted || joined == null) return;
    setState(() {
      _joinedTeam = joined.team.name;
      _problem = null;
    });
    await _refreshAfterJoin();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final state = ref.watch(authControllerProvider);
    final me = state is AuthPending ? state.me : null;
    final joinedTeam = _joinedTeam;
    return StatusLayout(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            l10n.pendingTitle,
            style: AxonTypography.heading1.copyWith(color: tokens.ink),
          ),
          const SizedBox(height: AxonSpacing.space1),
          Text(
            l10n.pendingBody,
            style: AxonTypography.body.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space5),
          Text(
            l10n.pendingTeamsTitle,
            style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space2),
          if (me != null && me.teams.isNotEmpty)
            Container(
              decoration: BoxDecoration(
                border: Border(
                  top: BorderSide(color: tokens.line),
                  bottom: BorderSide(color: tokens.line),
                ),
              ),
              child: Column(
                children: [
                  for (var i = 0; i < me.teams.length; i++) ...[
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        vertical: AxonSpacing.space2,
                      ),
                      child: Align(
                        alignment: Alignment.centerLeft,
                        child: Text(
                          me.teams[i].team.name,
                          style: AxonTypography.body.copyWith(
                            color: tokens.ink,
                          ),
                        ),
                      ),
                    ),
                    if (i < me.teams.length - 1)
                      Divider(color: tokens.line, height: 1),
                  ],
                ],
              ),
            )
          else
            Text(
              l10n.pendingTeamsEmpty,
              style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
            ),
          if (joinedTeam != null) ...[
            const SizedBox(height: AxonSpacing.space4),
            Semantics(
              liveRegion: true,
              child: Text(
                l10n.pendingJoined(joinedTeam),
                style: AxonTypography.body.copyWith(color: tokens.ink),
              ),
            ),
          ],
          if (_stillPending) ...[
            const SizedBox(height: AxonSpacing.space4),
            Semantics(
              liveRegion: true,
              child: Text(
                l10n.pendingStillPending,
                style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
              ),
            ),
          ],
          if (_problem != null) ...[
            const SizedBox(height: AxonSpacing.space4),
            ProblemAlert.fromApi(l10n, _problem!),
          ],
          const SizedBox(height: AxonSpacing.space4),
          Wrap(
            spacing: AxonSpacing.space2,
            runSpacing: AxonSpacing.space2,
            children: [
              AxonButton(
                label: _refreshing
                    ? l10n.pendingCheckingStatus
                    : l10n.pendingCheckStatus,
                onPressed: _refreshing ? null : _check,
              ),
              AxonButton(
                label: l10n.pendingHaveInvite,
                variant: AxonButtonVariant.secondary,
                onPressed: _openInviteDialog,
              ),
              AxonButton(
                label: l10n.authSignOut,
                variant: AxonButtonVariant.secondary,
                onPressed: () =>
                    ref.read(authControllerProvider.notifier).signOut(),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
