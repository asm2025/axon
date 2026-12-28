/// Builds the web invite link `<web_url>/invite#<code>`, or returns the bare code when the
/// deployment has no web URL.
String buildInviteLink(String? webUrl, String code) {
  final base = webUrl?.trim() ?? '';
  final trimmed = base.replaceFirst(RegExp(r'/+$'), '');
  if (trimmed.isEmpty) return code;
  return '$trimmed/invite#$code';
}

String _decode(String raw) {
  try {
    return Uri.decodeComponent(raw).trim();
  } on ArgumentError {
    return '';
  } on FormatException {
    return '';
  }
}

/// Extracts an invite code from a raw code, a web invite link or an app deep link.
String extractInviteCode(String raw) {
  final trimmed = raw.trim();
  if (trimmed.isEmpty || trimmed == '#') return '';
  final webIndex = trimmed.indexOf('/invite#');
  if (webIndex >= 0) {
    final rest = trimmed.substring(webIndex + '/invite#'.length);
    return _decode(rest.split(RegExp('[?&#/]')).first);
  }
  final deepIndex = trimmed.indexOf('/invite/');
  if (deepIndex >= 0) {
    final rest = trimmed.substring(deepIndex + '/invite/'.length);
    return _decode(rest.split(RegExp('[?#/]')).first);
  }
  if (trimmed.startsWith('#')) {
    return _decode(trimmed.substring(1));
  }
  if (trimmed.contains('://')) return '';
  return _decode(trimmed);
}

/// The invite code carried by [uri] when it is an invite path or deep link for [expectedScheme],
/// or `null` otherwise.
String? extractDeepLinkInviteCode(Uri uri, {String? expectedScheme}) {
  final scheme = uri.scheme;
  if (scheme.isNotEmpty && scheme != expectedScheme) return null;
  if (scheme.isNotEmpty && expectedScheme == null) return null;
  final segments = uri.pathSegments;
  String? raw;
  if (segments.length >= 2 && segments.first == 'invite') {
    raw = segments[1];
  } else if (scheme.isNotEmpty && uri.host == 'invite' && segments.isNotEmpty) {
    raw = segments.first;
  }
  if (raw == null) return null;
  final code = _decode(raw);
  return code.isEmpty ? null : code;
}
