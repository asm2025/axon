import 'package:intl/intl.dart';

import '../bridge/api/types.dart';
import '../l10n/generated/app_localizations.dart';

String _format(String? iso, DateFormat format) {
  if (iso == null || iso.isEmpty) return '—';
  final parsed = DateTime.tryParse(iso);
  if (parsed == null) return '—';
  return format.format(parsed.toLocal());
}

/// Formats an RFC 3339 timestamp as a local medium date and short time, or `—` when missing.
String formatDateTime(String? iso) =>
    _format(iso, DateFormat.yMMMd('en_US').add_jm());

/// Formats an RFC 3339 timestamp as a local medium date, or `—` when missing.
String formatDate(String? iso) => _format(iso, DateFormat.yMMMd('en_US'));

/// Whether [raw] is an absolute `http` or `https` URL with a host.
bool isSafeHttpUrl(String? raw) {
  if (raw == null || raw.isEmpty) return false;
  final uri = Uri.tryParse(raw);
  if (uri == null) return false;
  final scheme = uri.scheme.toLowerCase();
  return (scheme == 'http' || scheme == 'https') && uri.host.isNotEmpty;
}

/// The server's `clean_name` rule: 1 to 100 Unicode characters after trimming, with no control
/// characters.
bool isValidName(String raw) {
  final trimmed = raw.trim();
  final runes = trimmed.runes.toList();
  if (runes.isEmpty || runes.length > 100) return false;
  for (final rune in runes) {
    if (rune < 0x20 || (rune >= 0x7f && rune <= 0x9f)) return false;
  }
  return true;
}

String userRoleLabel(AppLocalizations l10n, UserRole role) => switch (role) {
  UserRole.admin => l10n.shellRoleAdmin,
  UserRole.member => l10n.shellRoleMember,
  UserRole.unknown => l10n.roleUnknown,
};

String teamRoleLabel(AppLocalizations l10n, TeamRole role) => switch (role) {
  TeamRole.owner => l10n.shellRoleOwner,
  TeamRole.member => l10n.shellRoleMember,
  TeamRole.unknown => l10n.roleUnknown,
};

String maskedTokenPrefix(String prefix) => '$prefix••••';
