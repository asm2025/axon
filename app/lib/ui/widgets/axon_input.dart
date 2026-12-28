import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

class AxonTextField extends StatelessWidget {
  const AxonTextField({
    super.key,
    required this.label,
    this.controller,
    this.placeholder,
    this.helper,
    this.error,
    this.obscureText = false,
    this.leadingIcon,
    this.keyboardType,
    this.onChanged,
    this.onSubmitted,
    this.autofocus = false,
    this.readOnly = false,
    this.mono = false,
    this.hideLabel = false,
    this.textInputAction,
  });

  final String label;
  final TextEditingController? controller;
  final String? placeholder;
  final String? helper;
  final String? error;
  final bool obscureText;
  final Widget? leadingIcon;
  final TextInputType? keyboardType;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final bool autofocus;
  final bool readOnly;
  final bool mono;
  final bool hideLabel;
  final TextInputAction? textInputAction;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final border = OutlineInputBorder(
      borderRadius: BorderRadius.circular(AxonRadius.sm),
      borderSide: BorderSide(
        color: tokens.lineStrong,
        width: AxonLayout.hairline,
      ),
    );
    final focusedBorder = OutlineInputBorder(
      borderRadius: BorderRadius.circular(AxonRadius.sm),
      borderSide: BorderSide(color: tokens.focus, width: AxonLayout.focusWidth),
    );
    final errorBorder = OutlineInputBorder(
      borderRadius: BorderRadius.circular(AxonRadius.sm),
      borderSide: BorderSide(color: tokens.danger, width: AxonLayout.hairline),
    );
    final field = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (!hideLabel) ...[
          Text(
            label,
            style: AxonTypography.bodyStrong.copyWith(color: tokens.ink),
          ),
          const SizedBox(height: AxonSpacing.space1),
        ],
        TextField(
          controller: controller,
          obscureText: obscureText,
          keyboardType: keyboardType,
          textInputAction: textInputAction,
          onChanged: onChanged,
          onSubmitted: onSubmitted,
          autofocus: autofocus,
          readOnly: readOnly,
          style: (mono ? AxonTypography.labelMono : AxonTypography.body)
              .copyWith(color: tokens.ink),
          cursorColor: tokens.accent,
          decoration: InputDecoration(
            hintText: placeholder,
            hintStyle: AxonTypography.body.copyWith(color: tokens.inkFaint),
            prefixIcon: leadingIcon == null
                ? null
                : IconTheme(
                    data: IconThemeData(color: tokens.inkMuted, size: 16),
                    child: leadingIcon!,
                  ),
            prefixIconConstraints: const BoxConstraints(
              minWidth: 36,
              minHeight: 36,
            ),
            filled: true,
            fillColor: tokens.raised,
            isDense: true,
            contentPadding: const EdgeInsets.symmetric(
              horizontal: AxonSpacing.space3,
              vertical: AxonSpacing.space3,
            ),
            enabledBorder: error == null ? border : errorBorder,
            border: border,
            focusedBorder: focusedBorder,
            errorBorder: errorBorder,
            focusedErrorBorder: errorBorder,
            errorStyle: const TextStyle(
              height: 0,
              fontSize: 0,
              color: Colors.transparent,
            ),
          ),
        ),
        if (error != null) ...[
          const SizedBox(height: AxonSpacing.space1),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                '✕',
                style: AxonTypography.caption.copyWith(color: tokens.danger),
              ),
              const SizedBox(width: AxonSpacing.space1),
              Expanded(
                child: Text(
                  error!,
                  style: AxonTypography.caption.copyWith(color: tokens.danger),
                ),
              ),
            ],
          ),
        ] else if (helper != null) ...[
          const SizedBox(height: AxonSpacing.space1),
          Text(
            helper!,
            style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
          ),
        ],
      ],
    );
    if (!hideLabel) return field;
    return Semantics(label: label, child: field);
  }
}
