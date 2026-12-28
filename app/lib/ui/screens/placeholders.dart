import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

class _Placeholder extends StatelessWidget {
  const _Placeholder({required this.title, required this.body});
  final String title;
  final String body;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(title, style: AxonTypography.heading1.copyWith(color: tokens.ink)),
        const SizedBox(height: AxonSpacing.space2),
        Text(body, style: AxonTypography.body.copyWith(color: tokens.inkMuted)),
      ],
    );
  }
}

class HomePlaceholder extends StatelessWidget {
  const HomePlaceholder({super.key});
  @override
  Widget build(BuildContext context) =>
      _Placeholder(title: context.l10n.homeTitle, body: context.l10n.homeBody);
}

class ProfilePlaceholder extends StatelessWidget {
  const ProfilePlaceholder({super.key});
  @override
  Widget build(BuildContext context) => _Placeholder(
    title: context.l10n.profileTitle,
    body: context.l10n.profileIdentityTitle,
  );
}

class TokensPlaceholder extends StatelessWidget {
  const TokensPlaceholder({super.key});
  @override
  Widget build(BuildContext context) => _Placeholder(
    title: context.l10n.tokensTitle,
    body: context.l10n.tokensDescription,
  );
}

class TeamsPlaceholder extends StatelessWidget {
  const TeamsPlaceholder({super.key});
  @override
  Widget build(BuildContext context) => _Placeholder(
    title: context.l10n.teamsTitle,
    body: context.l10n.teamsDescription,
  );
}

class UsersPlaceholder extends StatelessWidget {
  const UsersPlaceholder({super.key});
  @override
  Widget build(BuildContext context) => _Placeholder(
    title: context.l10n.adminUsersTitle,
    body: context.l10n.adminUsersDescription,
  );
}

class NotFoundPlaceholder extends StatelessWidget {
  const NotFoundPlaceholder({super.key});
  @override
  Widget build(BuildContext context) => Scaffold(
    backgroundColor: context.axonTokens.ground,
    body: Center(
      child: Padding(
        padding: const EdgeInsets.all(AxonSpacing.space6),
        child: _Placeholder(
          title: context.l10n.notFoundTitle,
          body: context.l10n.notFoundBody,
        ),
      ),
    ),
  );
}
