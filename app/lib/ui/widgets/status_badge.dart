import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

enum AxonStatus { serving, ok, warn, down, idle }

class AxonStatusBadge extends StatelessWidget {
  const AxonStatusBadge({
    super.key,
    required this.status,
    required this.label,
    this.meta,
  });
  final AxonStatus status;
  final String label;
  final String? meta;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final (glyph, color) = switch (status) {
      AxonStatus.serving => ('◆', tokens.accent),
      AxonStatus.ok => ('●', tokens.success),
      AxonStatus.warn => ('▲', tokens.warning),
      AxonStatus.down => ('✕', tokens.danger),
      AxonStatus.idle => ('○', tokens.inkFaint),
    };
    return Semantics(
      label: meta == null ? '$label $glyph' : '$label $glyph $meta',
      child: ExcludeSemantics(
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              glyph,
              style: AxonTypography.bodyStrong.copyWith(color: color),
            ),
            const SizedBox(width: AxonSpacing.space1),
            Text(
              label,
              style: AxonTypography.body.copyWith(
                color: status == AxonStatus.idle ? tokens.inkMuted : tokens.ink,
              ),
            ),
            if (meta != null) ...[
              const SizedBox(width: AxonSpacing.space1),
              Text(
                meta!,
                style: AxonTypography.metric.copyWith(color: tokens.inkMuted),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class AxonEnvChip extends StatelessWidget {
  const AxonEnvChip({super.key, required this.env});
  final String env;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final production = env == 'production';
    return Semantics(
      label: production ? '▲ $env' : env,
      child: ExcludeSemantics(
        child: Container(
          padding: const EdgeInsets.symmetric(
            horizontal: AxonSpacing.space2,
            vertical: 2,
          ),
          decoration: BoxDecoration(
            color: tokens.ground,
            borderRadius: BorderRadius.circular(AxonRadius.xs),
            border: Border.all(color: tokens.line, width: AxonLayout.hairline),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (production) ...[
                Text(
                  '▲',
                  style: AxonTypography.labelMono.copyWith(
                    color: tokens.warning,
                  ),
                ),
                const SizedBox(width: AxonSpacing.space1),
              ],
              Text(
                env,
                style: AxonTypography.labelMono.copyWith(
                  color: tokens.inkMuted,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class AxonEnvMark extends StatelessWidget {
  const AxonEnvMark({super.key, required this.env});
  final String env;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final production = env == 'production';
    final label = switch (env) {
      'development' => 'dev',
      'production' => '▲',
      _ => env,
    };
    return Semantics(
      label: env,
      child: Tooltip(
        message: env,
        excludeFromSemantics: true,
        child: ExcludeSemantics(
          child: Text(
            label,
            style: AxonTypography.labelMono.copyWith(
              color: production ? tokens.warning : tokens.inkMuted,
            ),
          ),
        ),
      ),
    );
  }
}
