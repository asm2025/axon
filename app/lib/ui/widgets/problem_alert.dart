import 'package:material_ui/material_ui.dart';

import '../../bridge/api/types.dart';
import '../../bridge/error.dart';
import '../../l10n/generated/app_localizations.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

/// The `code` of a problem document as the API and the web client spell it.
String errorCodeWireName(ErrorCode code) => code.name.replaceAllMapped(
  RegExp('[A-Z]'),
  (match) => '_${match[0]!.toLowerCase()}',
);

String errorCodeText(
  AppLocalizations l10n,
  ErrorCode? code, {
  bool wrongApiKey = false,
}) {
  if (wrongApiKey && (code == null || code == ErrorCode.unauthenticated)) {
    return l10n.errorsWrongApiKey;
  }
  return switch (code) {
    ErrorCode.badRequest => l10n.errorsBadRequest,
    ErrorCode.headerNotAllowed => l10n.errorsHeaderNotAllowed,
    ErrorCode.unauthenticated => l10n.errorsUnauthenticated,
    ErrorCode.accountPending => l10n.errorsAccountPending,
    ErrorCode.accountDisabled => l10n.errorsAccountDisabled,
    ErrorCode.forbidden => l10n.errorsForbidden,
    ErrorCode.gatewayTokenNotAllowed => l10n.errorsGatewayTokenNotAllowed,
    ErrorCode.notFound => l10n.errorsNotFound,
    ErrorCode.methodNotAllowed => l10n.errorsMethodNotAllowed,
    ErrorCode.conflict => l10n.errorsConflict,
    ErrorCode.lastAdmin => l10n.errorsLastAdmin,
    ErrorCode.lastTeamOwner => l10n.errorsLastTeamOwner,
    ErrorCode.soleTeamOwner => l10n.errorsSoleTeamOwner,
    ErrorCode.tokenLimitReached => l10n.errorsTokenLimitReached,
    ErrorCode.payloadTooLarge => l10n.errorsPayloadTooLarge,
    ErrorCode.unsupportedMediaType => l10n.errorsUnsupportedMediaType,
    ErrorCode.validationFailed => l10n.errorsValidationFailed,
    ErrorCode.inviteInvalid => l10n.errorsInviteInvalid,
    ErrorCode.rateLimited => l10n.errorsRateLimited,
    ErrorCode.internal => l10n.errorsInternal,
    ErrorCode.serviceUnavailable => l10n.errorsServiceUnavailable,
    ErrorCode.requestTimeout => l10n.errorsRequestTimeout,
    ErrorCode.providerAuthFailed => l10n.errorsProviderAuthFailed,
    ErrorCode.providerFailed => l10n.errorsProviderFailed,
    ErrorCode.providerTimeout => l10n.errorsProviderTimeout,
    ErrorCode.unsupportedParameter => l10n.errorsUnsupportedParameter,
    ErrorCode.contextLengthExceeded => l10n.errorsContextLengthExceeded,
    ErrorCode.providerRejected => l10n.errorsProviderRejected,
    ErrorCode.modelNotFound => l10n.errorsModelNotFound,
    ErrorCode.capabilityUnsupported => l10n.errorsCapabilityUnsupported,
    ErrorCode.quotaExceeded => l10n.errorsQuotaExceeded,
    ErrorCode.noCapableProvider => l10n.errorsNoCapableProvider,
    ErrorCode.unknown => l10n.errorsUnknown,
    null => l10n.errorsUnknown,
  };
}

String apiErrorKindText(AppLocalizations l10n, ApiErrorKind kind) {
  return switch (kind) {
    ApiErrorKind.network => l10n.errorsNetworkError,
    ApiErrorKind.storage => l10n.errorsStorageError,
    ApiErrorKind.timeout => l10n.errorsRequestTimeout,
    ApiErrorKind.invalidUrl => l10n.authServerInvalid,
    ApiErrorKind.notSignedIn => l10n.errorsUnauthenticated,
    ApiErrorKind.signIn => l10n.authSignInFailed,
    ApiErrorKind.canceled => l10n.errorsUnknown,
    ApiErrorKind.problem ||
    ApiErrorKind.unexpectedStatus ||
    ApiErrorKind.internal => l10n.errorsUnknown,
  };
}

class ProblemAlert extends StatelessWidget {
  const ProblemAlert({
    super.key,
    required this.l10n,
    this.code,
    this.title,
    this.detail,
    this.requestId,
    this.wrongApiKey = false,
  });

  factory ProblemAlert.fromApi(
    AppLocalizations l10n,
    ApiError error, {
    Key? key,
    String? title,
    bool wrongApiKey = false,
  }) => ProblemAlert(
    key: key,
    l10n: l10n,
    code: error.code,
    title:
        title ??
        (error.code == null ? apiErrorKindText(l10n, error.kind) : null),
    detail: error.detail,
    requestId: error.requestId,
    wrongApiKey: wrongApiKey,
  );

  final AppLocalizations l10n;
  final ErrorCode? code;
  final String? title;
  final String? detail;
  final String? requestId;
  final bool wrongApiKey;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final body =
        title ?? errorCodeText(l10n, this.code, wrongApiKey: wrongApiKey);
    final code = this.code;
    final meta = [
      if (code != null) errorCodeWireName(code),
      ?requestId,
    ].join(' · ');
    return Semantics(
      liveRegion: true,
      child: Container(
        width: double.infinity,
        padding: const EdgeInsets.all(AxonSpacing.space3),
        decoration: BoxDecoration(
          color: tokens.surface,
          borderRadius: BorderRadius.circular(AxonRadius.sm),
          border: Border.all(color: tokens.line, width: AxonLayout.hairline),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  '✕',
                  style: AxonTypography.bodyStrong.copyWith(
                    color: tokens.danger,
                  ),
                ),
                const SizedBox(width: AxonSpacing.space2),
                Expanded(
                  child: Text(
                    body,
                    style: AxonTypography.bodyStrong.copyWith(
                      color: tokens.ink,
                    ),
                  ),
                ),
              ],
            ),
            if (detail != null && detail!.isNotEmpty) ...[
              const SizedBox(height: AxonSpacing.space1),
              Text(
                detail!,
                style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
              ),
            ],
            if (meta.isNotEmpty) ...[
              const SizedBox(height: AxonSpacing.space2),
              Text(
                meta,
                style: tabularNumbers(AxonTypography.labelMono)
                    .copyWith(color: tokens.inkMuted),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
