import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../bridge/api/types.dart';
import '../../bridge/error.dart';
import '../../l10n/generated/app_localizations.dart';
import '../../l10n/l10n.dart';
import '../../providers/session_fetch.dart';
import '../../providers/tokens_provider.dart';
import '../../services/axon_bridge.dart';
import '../../utils/format.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/axon_dialog.dart';
import '../widgets/axon_input.dart';
import '../widgets/axon_notice.dart';
import '../widgets/confirm_dialog.dart';
import '../widgets/copy_button.dart';
import '../widgets/eyebrow.dart';
import '../widgets/page_header.dart';
import '../widgets/problem_alert.dart';
import '../widgets/section_panel.dart';
import '../widgets/status_badge.dart';

enum _TokenExpiry { never, d30, d90, d365, custom }

String _expiryLabel(AppLocalizations l10n, _TokenExpiry expiry) =>
    switch (expiry) {
      _TokenExpiry.never => l10n.tokensExpiryNever,
      _TokenExpiry.d30 => l10n.tokensExpiry30d,
      _TokenExpiry.d90 => l10n.tokensExpiry90d,
      _TokenExpiry.d365 => l10n.tokensExpiry365d,
      _TokenExpiry.custom => l10n.tokensExpiryCustom,
    };

bool _isExpired(BridgeToken token, DateTime loadedAt) {
  final raw = token.expiresAt;
  if (raw == null) return false;
  final parsed = DateTime.tryParse(raw);
  if (parsed == null) return false;
  return !parsed.toUtc().isAfter(loadedAt.toUtc());
}

String _teamOptionLabel(BridgeTeam team, Set<String> duplicateNames) {
  if (!duplicateNames.contains(team.name)) return team.name;
  final id = team.id;
  return '${id.substring(math.max(0, id.length - 8))} · ${team.name}';
}

class TokensScreen extends ConsumerWidget {
  const TokensScreen({super.key});

  Future<void> _showCreateDialog(BuildContext context, WidgetRef ref) {
    // The user can have joined a team in another client since the profile was loaded.
    unawaited(ref.read(authControllerProvider.notifier).refreshMe());
    return showAxonDialog<void>(
      context: context,
      builder: (_) => const _CreateTokenDialog(),
    );
  }

  Future<void> _showRevokeDialog(
    BuildContext context,
    WidgetRef ref,
    BridgeToken token,
  ) {
    final l10n = context.l10n;
    return showAxonDialog<bool>(
      context: context,
      builder: (_) => AxonConfirmDialog(
        title: l10n.tokensRevokeTitle,
        description: l10n.tokensRevokeDescription(
          token.name,
          maskedTokenPrefix(token.prefix),
        ),
        confirmLabel: l10n.tokensRevoke,
        pendingLabel: l10n.tokensRevoking,
        onConfirm: () => _revoke(context, ref, token),
      ),
    );
  }

  Future<ApiError?> _revoke(
    BuildContext context,
    WidgetRef ref,
    BridgeToken token,
  ) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    try {
      await ref.read(bridgeProvider).revokeToken(token.id);
      if (!context.mounted || !controller.isCurrentSession(gen)) return null;
      ref.invalidate(tokensProvider);
      showAxonNotice(context, context.l10n.tokensRevoked(token.name));
      return null;
    } catch (error) {
      if (!context.mounted || !controller.isCurrentSession(gen)) return null;
      return controller.handleError(error);
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final async = ref.watch(tokensProvider);
    final phone = MediaQuery.sizeOf(context).width < 600;

    Widget body;
    if (async.isFirstLoad) {
      body = Text(
        l10n.tokensLoading,
        style: AxonTypography.body.copyWith(color: tokens.inkMuted),
      );
    } else if (async.hasError) {
      final error = async.error;
      body = Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (error is ApiError)
            ProblemAlert.fromApi(l10n, error)
          else
            ProblemAlert(l10n: l10n),
          const SizedBox(height: AxonSpacing.space3),
          AxonButton(
            label: l10n.commonRetry,
            variant: AxonButtonVariant.secondary,
            onPressed: () => ref.invalidate(tokensProvider),
          ),
        ],
      );
    } else {
      final data = async.requireValue;
      if (data.tokens.isEmpty) {
        body = Text(
          l10n.tokensEmpty,
          style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
        );
      } else if (phone) {
        body = _TokenList(
          tokens: data.tokens,
          loadedAt: data.loadedAt,
          onRevoke: (token) => _showRevokeDialog(context, ref, token),
        );
      } else {
        body = _TokenTable(
          tokens: data.tokens,
          loadedAt: data.loadedAt,
          onRevoke: (token) => _showRevokeDialog(context, ref, token),
        );
      }
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        AxonPageHeader(
          title: l10n.tokensTitle,
          description: l10n.tokensDescription,
          actions: [
            AxonButton(
              label: l10n.tokensCreate,
              onPressed: () => _showCreateDialog(context, ref),
            ),
          ],
        ),
        const SizedBox(height: AxonSpacing.space6),
        body,
      ],
    );
  }
}

class _TokenTable extends StatelessWidget {
  const _TokenTable({
    required this.tokens,
    required this.loadedAt,
    required this.onRevoke,
  });

  final List<BridgeToken> tokens;
  final DateTime loadedAt;
  final ValueChanged<BridgeToken> onRevoke;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    return LayoutBuilder(
      builder: (context, constraints) {
        final width = math.max(constraints.maxWidth, 760.0);
        return AxonSurfacePanel(
          child: SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: SizedBox(
              width: width,
              child: Column(
                key: const ValueKey('tokens-table'),
                mainAxisSize: MainAxisSize.min,
                children: [
                  Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: AxonSpacing.space4,
                      vertical: AxonSpacing.space2,
                    ),
                    child: Row(
                      spacing: AxonSpacing.space3,
                      children: [
                        Expanded(
                          flex: 3,
                          child: AxonEyebrow(l10n.tokensColumnsName),
                        ),
                        Expanded(
                          flex: 2,
                          child: AxonEyebrow(l10n.tokensColumnsOwner),
                        ),
                        Expanded(
                          flex: 3,
                          child: AxonEyebrow(l10n.tokensColumnsToken),
                        ),
                        Expanded(
                          flex: 2,
                          child: AxonEyebrow(
                            l10n.tokensColumnsExpires,
                            align: TextAlign.right,
                          ),
                        ),
                        Expanded(
                          flex: 2,
                          child: AxonEyebrow(
                            l10n.tokensColumnsLastUsed,
                            align: TextAlign.right,
                          ),
                        ),
                        SizedBox(
                          width: 112,
                          child: AxonEyebrow(
                            l10n.tokensColumnsActions,
                            align: TextAlign.right,
                          ),
                        ),
                      ],
                    ),
                  ),
                  Divider(color: colors.line, height: 1),
                  for (var i = 0; i < tokens.length; i++) ...[
                    _TokenRow(
                      token: tokens[i],
                      loadedAt: loadedAt,
                      onRevoke: onRevoke,
                    ),
                    if (i < tokens.length - 1)
                      Divider(color: colors.line, height: 1),
                  ],
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

class _TokenRow extends StatelessWidget {
  const _TokenRow({
    required this.token,
    required this.loadedAt,
    required this.onRevoke,
  });

  final BridgeToken token;
  final DateTime loadedAt;
  final ValueChanged<BridgeToken> onRevoke;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    final expired = _isExpired(token, loadedAt);
    final expiresAt = token.expiresAt;
    final lastUsedAt = token.lastUsedAt;
    return Padding(
      padding: const EdgeInsets.symmetric(
        horizontal: AxonSpacing.space4,
        vertical: AxonSpacing.space3,
      ),
      child: Row(
        spacing: AxonSpacing.space3,
        children: [
          Expanded(
            flex: 3,
            child: Text(
              token.name,
              key: ValueKey('token-name-${token.id}'),
              style: AxonTypography.bodyStrong.copyWith(color: colors.ink),
            ),
          ),
          Expanded(
            flex: 2,
            child: Text(
              token.teamName ?? l10n.tokensOwnerPersonal,
              key: ValueKey('token-owner-${token.id}'),
              style: AxonTypography.body.copyWith(
                color: token.teamName != null ? colors.ink : colors.inkMuted,
              ),
            ),
          ),
          Expanded(
            flex: 3,
            child: Text(
              maskedTokenPrefix(token.prefix),
              key: ValueKey('token-prefix-${token.id}'),
              style: AxonTypography.labelMono.copyWith(color: colors.inkMuted),
            ),
          ),
          Expanded(
            flex: 2,
            child: Align(
              alignment: Alignment.centerRight,
              child: expiresAt == null
                  ? Text(
                      l10n.commonNever,
                      style: tabularNumbers(AxonTypography.metric)
                          .copyWith(color: colors.ink),
                    )
                  : Column(
                      crossAxisAlignment: CrossAxisAlignment.end,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        if (expired) ...[
                          AxonStatusBadge(
                            status: AxonStatus.warn,
                            label: l10n.tokensExpired,
                          ),
                          const SizedBox(height: AxonSpacing.space1),
                        ],
                        Text(
                          formatDateTime(expiresAt),
                          key: ValueKey('token-expires-${token.id}'),
                          style: tabularNumbers(AxonTypography.metric).copyWith(
                            color: expired ? colors.inkMuted : colors.ink,
                          ),
                        ),
                      ],
                    ),
            ),
          ),
          Expanded(
            flex: 2,
            child: Align(
              alignment: Alignment.centerRight,
              child: Text(
                lastUsedAt == null
                    ? l10n.commonNever
                    : formatDateTime(lastUsedAt),
                key: ValueKey('token-lastused-${token.id}'),
                style: tabularNumbers(AxonTypography.metric)
                    .copyWith(color: colors.ink),
              ),
            ),
          ),
          SizedBox(
            width: 112,
            child: Align(
              alignment: Alignment.centerRight,
              child: AxonButton(
                label: l10n.tokensRevoke,
                variant: AxonButtonVariant.ghostDanger,
                small: true,
                onPressed: () => onRevoke(token),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _TokenList extends StatelessWidget {
  const _TokenList({
    required this.tokens,
    required this.loadedAt,
    required this.onRevoke,
  });

  final List<BridgeToken> tokens;
  final DateTime loadedAt;
  final ValueChanged<BridgeToken> onRevoke;

  @override
  Widget build(BuildContext context) {
    final colors = context.axonTokens;
    return AxonSurfacePanel(
      child: Column(
        key: const ValueKey('tokens-list'),
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var i = 0; i < tokens.length; i++) ...[
            _TokenListItem(
              token: tokens[i],
              loadedAt: loadedAt,
              onRevoke: onRevoke,
            ),
            if (i < tokens.length - 1) Divider(color: colors.line, height: 1),
          ],
        ],
      ),
    );
  }
}

class _TokenListItem extends StatelessWidget {
  const _TokenListItem({
    required this.token,
    required this.loadedAt,
    required this.onRevoke,
  });

  final BridgeToken token;
  final DateTime loadedAt;
  final ValueChanged<BridgeToken> onRevoke;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    final expired = _isExpired(token, loadedAt);
    final expiresAt = token.expiresAt;
    final lastUsedAt = token.lastUsedAt;
    final metricStyle = tabularNumbers(AxonTypography.metric)
        .copyWith(color: colors.inkMuted);

    Widget meta(String label, String value, {TextStyle? style}) => Padding(
      padding: const EdgeInsets.only(top: AxonSpacing.space1),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Expanded(child: AxonEyebrow(label)),
          const SizedBox(width: AxonSpacing.space2),
          Flexible(
            child: Text(
              value,
              textAlign: TextAlign.right,
              style: style ?? metricStyle,
            ),
          ),
        ],
      ),
    );

    return Padding(
      padding: const EdgeInsets.symmetric(vertical: AxonSpacing.space3),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Text(
                  token.name,
                  style: AxonTypography.bodyStrong.copyWith(color: colors.ink),
                ),
              ),
              if (expired) ...[
                const SizedBox(width: AxonSpacing.space2),
                AxonStatusBadge(
                  status: AxonStatus.warn,
                  label: l10n.tokensExpired,
                ),
              ],
            ],
          ),
          const SizedBox(height: AxonSpacing.space1),
          Text(
            maskedTokenPrefix(token.prefix),
            style: AxonTypography.labelMono.copyWith(color: colors.inkMuted),
          ),
          meta(
            l10n.tokensColumnsOwner,
            token.teamName ?? l10n.tokensOwnerPersonal,
            style: AxonTypography.body.copyWith(
              color: token.teamName != null ? colors.ink : colors.inkMuted,
            ),
          ),
          meta(
            l10n.tokensColumnsExpires,
            expiresAt == null ? l10n.commonNever : formatDateTime(expiresAt),
          ),
          meta(
            l10n.tokensColumnsLastUsed,
            lastUsedAt == null ? l10n.commonNever : formatDateTime(lastUsedAt),
          ),
          const SizedBox(height: AxonSpacing.space2),
          Align(
            alignment: Alignment.centerRight,
            child: AxonButton(
              label: l10n.tokensRevoke,
              variant: AxonButtonVariant.ghostDanger,
              small: true,
              onPressed: () => onRevoke(token),
            ),
          ),
        ],
      ),
    );
  }
}

class _CreateTokenDialog extends ConsumerStatefulWidget {
  const _CreateTokenDialog();

  @override
  ConsumerState<_CreateTokenDialog> createState() => _CreateTokenDialogState();
}

class _CreateTokenDialogState extends ConsumerState<_CreateTokenDialog> {
  final _nameController = TextEditingController();
  String? _teamId;
  _TokenExpiry _expiry = _TokenExpiry.never;
  DateTime? _customExpiry;
  String? _nameError;
  String? _customExpiryError;
  ApiError? _problem;
  bool _creating = false;
  bool _reveal = false;
  String? _createdSecret;

  @override
  void dispose() {
    _createdSecret = null;
    _nameController.dispose();
    super.dispose();
  }

  Future<void> _pickCustomExpiry() async {
    final now = DateTime.now();
    final initial = _customExpiry ?? now;
    final date = await showDatePicker(
      context: context,
      initialDate: initial.isBefore(DateTime(2020, 1, 1)) ? now : initial,
      firstDate: DateTime(2020, 1, 1),
      lastDate: DateTime(2100, 12, 31),
    );
    if (!mounted || date == null) return;
    final time = await showTimePicker(
      context: context,
      initialTime: TimeOfDay.fromDateTime(initial),
    );
    if (!mounted || time == null) return;
    setState(() {
      _customExpiry = DateTime(
        date.year,
        date.month,
        date.day,
        time.hour,
        time.minute,
      );
      _customExpiryError = null;
    });
  }

  String? _selectedTeamId(List<BridgeTeamMembership> teams) {
    final teamId = _teamId;
    if (teamId == null) return null;
    return teams.any((membership) => membership.team.id == teamId)
        ? teamId
        : null;
  }

  String? _expiresAtFor(AppLocalizations l10n, DateTime now) {
    switch (_expiry) {
      case _TokenExpiry.never:
        return null;
      case _TokenExpiry.d30:
        return now.toUtc().add(const Duration(days: 30)).toIso8601String();
      case _TokenExpiry.d90:
        return now.toUtc().add(const Duration(days: 90)).toIso8601String();
      case _TokenExpiry.d365:
        return now.toUtc().add(const Duration(days: 365)).toIso8601String();
      case _TokenExpiry.custom:
        final selected = _customExpiry;
        if (selected == null || !selected.isAfter(now)) {
          _customExpiryError = l10n.tokensCustomExpiryError;
          return null;
        }
        return selected.toUtc().toIso8601String();
    }
  }

  Future<void> _submit() async {
    final l10n = context.l10n;
    if (!isValidName(_nameController.text)) {
      setState(() {
        _nameError = l10n.tokensNameError;
        _customExpiryError = null;
        _problem = null;
      });
      return;
    }
    _customExpiryError = null;
    final expiresAt = _expiresAtFor(l10n, DateTime.now());
    if (_customExpiryError != null) {
      setState(() {
        _nameError = null;
        _problem = null;
      });
      return;
    }
    setState(() {
      _nameError = null;
      _creating = true;
      _problem = null;
    });
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    final authState = ref.read(authControllerProvider);
    final teams = authState is AuthAuthenticated
        ? authState.me.teams
        : const <BridgeTeamMembership>[];
    final teamId = _selectedTeamId(teams);
    try {
      final created = await ref
          .read(bridgeProvider)
          .createToken(
            name: _nameController.text.trim(),
            teamId: teamId,
            expiresAt: expiresAt,
          );
      if (!mounted || !controller.isCurrentSession(gen)) return;
      ref.invalidate(tokensProvider);
      setState(() {
        _creating = false;
        _reveal = true;
        _createdSecret = created.secret;
      });
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) return;
      final api = controller.handleError(error);
      if (!mounted) return;
      if (api == null) {
        Navigator.of(context).maybePop();
        return;
      }
      if (teamId != null && api.code == ErrorCode.notFound) {
        unawaited(controller.refreshMe());
        ref.invalidate(tokensProvider);
      }
      setState(() {
        _creating = false;
        _problem = api;
      });
    }
  }

  void _closeReveal() {
    // Without a rebuild: the form must not show again while the dialog closes.
    _createdSecret = null;
    Navigator.of(context).pop();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    if (_reveal) {
      final secret = _createdSecret ?? '';
      return AxonDialog(
        title: l10n.tokensRevealTitle,
        description: l10n.tokensRevealWarning,
        dismissible: false,
        actions: [AxonButton(label: l10n.tokensDone, onPressed: _closeReveal)],
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            AxonStatusBadge(
              status: AxonStatus.warn,
              label: l10n.tokensRevealOnce,
            ),
            const SizedBox(height: AxonSpacing.space3),
            Container(
              width: double.infinity,
              padding: const EdgeInsets.all(AxonSpacing.space3),
              decoration: BoxDecoration(
                color: colors.raised,
                borderRadius: BorderRadius.circular(AxonRadius.md),
                border: Border.all(
                  color: colors.line,
                  width: AxonLayout.hairline,
                ),
              ),
              child: SelectableText(
                secret,
                style: AxonTypography.code.copyWith(color: colors.ink),
              ),
            ),
            const SizedBox(height: AxonSpacing.space3),
            AxonCopyButton(value: secret),
          ],
        ),
      );
    }

    final authState = ref.watch(authControllerProvider);
    final teams = authState is AuthAuthenticated
        ? authState.me.teams
        : const <BridgeTeamMembership>[];
    final selectedTeamId = _selectedTeamId(teams);
    final names = teams.map((membership) => membership.team.name).toList();
    final duplicateNames = names
        .where((name) => names.indexOf(name) != names.lastIndexOf(name))
        .toSet();
    final errorStyle = AxonTypography.caption.copyWith(color: colors.danger);
    return AxonDialog(
      title: l10n.tokensCreateTitle,
      description: l10n.tokensCreateDescription,
      dismissible: !_creating,
      actions: [
        AxonButton(
          label: l10n.commonCancel,
          variant: AxonButtonVariant.secondary,
          onPressed: _creating ? null : () => Navigator.of(context).pop(),
        ),
        AxonButton(
          label: _creating ? l10n.tokensCreating : l10n.tokensCreate,
          onPressed: _creating ? null : _submit,
        ),
      ],
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          AxonTextField(
            label: l10n.tokensNameLabel,
            controller: _nameController,
            placeholder: l10n.tokensNamePlaceholder,
            helper: l10n.tokensNameHelp,
            error: _nameError,
          ),
          const SizedBox(height: AxonSpacing.space4),
          Text(
            l10n.tokensOwnerLabel,
            style: AxonTypography.bodyStrong.copyWith(color: colors.ink),
          ),
          const SizedBox(height: AxonSpacing.space2),
          Wrap(
            spacing: AxonSpacing.space2,
            runSpacing: AxonSpacing.space2,
            children: [
              AxonButton(
                label: l10n.tokensOwnerPersonal,
                variant: selectedTeamId == null
                    ? AxonButtonVariant.secondary
                    : AxonButtonVariant.ghost,
                small: true,
                selected: selectedTeamId == null,
                onPressed: _creating
                    ? null
                    : () => setState(() {
                        _teamId = null;
                      }),
              ),
              for (final membership in teams)
                AxonButton(
                  label: _teamOptionLabel(membership.team, duplicateNames),
                  variant: selectedTeamId == membership.team.id
                      ? AxonButtonVariant.secondary
                      : AxonButtonVariant.ghost,
                  small: true,
                  selected: selectedTeamId == membership.team.id,
                  onPressed: _creating
                      ? null
                      : () => setState(() {
                          _teamId = membership.team.id;
                        }),
                ),
            ],
          ),
          const SizedBox(height: AxonSpacing.space4),
          Text(
            l10n.tokensExpiryLabel,
            style: AxonTypography.bodyStrong.copyWith(color: colors.ink),
          ),
          const SizedBox(height: AxonSpacing.space2),
          Wrap(
            spacing: AxonSpacing.space2,
            runSpacing: AxonSpacing.space2,
            children: [
              for (final expiry in _TokenExpiry.values)
                AxonButton(
                  label: _expiryLabel(l10n, expiry),
                  variant: _expiry == expiry
                      ? AxonButtonVariant.secondary
                      : AxonButtonVariant.ghost,
                  small: true,
                  selected: _expiry == expiry,
                  onPressed: _creating
                      ? null
                      : () => setState(() {
                          _expiry = expiry;
                          _customExpiryError = null;
                        }),
                ),
            ],
          ),
          if (_expiry == _TokenExpiry.custom) ...[
            const SizedBox(height: AxonSpacing.space3),
            Text(
              l10n.tokensCustomExpiryLabel,
              style: AxonTypography.bodyStrong.copyWith(color: colors.ink),
            ),
            const SizedBox(height: AxonSpacing.space2),
            Wrap(
              spacing: AxonSpacing.space2,
              runSpacing: AxonSpacing.space2,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                AxonButton(
                  label: l10n.tokensCustomExpiryPick,
                  variant: AxonButtonVariant.secondary,
                  small: true,
                  onPressed: _creating ? null : _pickCustomExpiry,
                ),
                if (_customExpiry != null)
                  Text(
                    formatDateTime(_customExpiry!.toUtc().toIso8601String()),
                    style: tabularNumbers(AxonTypography.metric)
                        .copyWith(color: colors.ink),
                  ),
              ],
            ),
            if (_customExpiryError != null) ...[
              const SizedBox(height: AxonSpacing.space1),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text('✕', style: errorStyle),
                  const SizedBox(width: AxonSpacing.space1),
                  Expanded(child: Text(_customExpiryError!, style: errorStyle)),
                ],
              ),
            ],
          ],
          if (_problem != null) ...[
            const SizedBox(height: AxonSpacing.space4),
            ProblemAlert.fromApi(l10n, _problem!),
          ],
        ],
      ),
    );
  }
}
