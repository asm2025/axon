import 'package:axon/utils/format.dart';
import 'package:axon/utils/invite.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('is_safe_http_url_accepts_http_and_https_and_rejects_other_schemes', () {
    expect(isSafeHttpUrl('https://axongw.local:44400/ui/console'), isTrue);
    expect(isSafeHttpUrl('http://127.0.0.1:8080'), isTrue);
    expect(isSafeHttpUrl('javascript:alert(1)'), isFalse);
    expect(isSafeHttpUrl('data:text/html,x'), isFalse);
    expect(isSafeHttpUrl('file:///etc/passwd'), isFalse);
    expect(isSafeHttpUrl('ftp://host'), isFalse);
    expect(isSafeHttpUrl(''), isFalse);
    expect(isSafeHttpUrl(null), isFalse);
  });

  test('format_date_and_date_time_handle_valid_and_missing_values', () {
    expect(formatDate('2026-12-26T12:34:56Z'), isNotEmpty);
    expect(formatDateTime('2026-12-26T12:34:56Z'), isNotEmpty);
    for (final raw in [null, '', 'not-a-date']) {
      expect(formatDate(raw), '—');
      expect(formatDateTime(raw), '—');
    }
  });

  test('is_valid_name_enforces_trimmed_length_and_rejects_control_chars', () {
    expect(isValidName('ci-runner'), isTrue);
    expect(isValidName(' a '), isTrue);
    expect(isValidName('x' * 100), isTrue);
    expect(isValidName('\u{1F600}' * 100), isTrue);
    expect(isValidName(''), isFalse);
    expect(isValidName('   '), isFalse);
    expect(isValidName('x' * 101), isFalse);
    expect(isValidName('bad\nname'), isFalse);
    expect(isValidName('bad\u0085name'), isFalse);
  });

  test(
    'build_invite_link_formats_web_url_with_fragment_or_falls_back_to_code',
    () {
      expect(
        buildInviteLink('https://axongw.local:44415/', 'axi_abc'),
        'https://axongw.local:44415/invite#axi_abc',
      );
      expect(buildInviteLink(null, 'axi_abc'), 'axi_abc');
    },
  );

  test('extract_invite_code_parses_raw_web_and_app_deep_links', () {
    for (final raw in [
      '  axi_123  ',
      'https://axongw.local:44415/invite#axi_123',
      'io.github.asm2025.axon.dev:/invite/axi_123',
      'io.github.asm2025.axon.qa://invite/axi_123',
      'io.github.asm2025.axon:/invite/axi%5F123',
    ]) {
      expect(extractInviteCode(raw), 'axi_123', reason: raw);
    }
    for (final raw in ['', '#', 'https://axongw.local:44415/invite#']) {
      expect(extractInviteCode(raw), '', reason: raw);
    }
  });

  test('extract_deep_link_invite_code_checks_expected_scheme', () {
    expect(
      extractDeepLinkInviteCode(
        Uri.parse('io.github.asm2025.axon.dev:/invite/axi_123'),
        expectedScheme: 'io.github.asm2025.axon.dev',
      ),
      'axi_123',
    );
    expect(extractDeepLinkInviteCode(Uri.parse('/invite/axi_123')), 'axi_123');
    expect(
      extractDeepLinkInviteCode(
        Uri.parse('io.github.asm2025.axon.qa:/invite/axi_123'),
        expectedScheme: 'io.github.asm2025.axon.dev',
      ),
      isNull,
    );
    expect(
      extractDeepLinkInviteCode(
        Uri.parse('io.github.asm2025.axon.dev:/auth/callback?code=x'),
        expectedScheme: 'io.github.asm2025.axon.dev',
      ),
      isNull,
    );
  });
}
