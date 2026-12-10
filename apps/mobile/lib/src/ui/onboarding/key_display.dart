import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:qr_flutter/qr_flutter.dart';

/// The web's wording.
const keyWarning =
    "Save this key in your password manager. If you lose it and every device, "
    "your tasks can't be recovered.";

/// The key in a selectable box with Copy and the warning, and optionally a QR
/// code of the join link [qrData] (`prio://join?server=…&key=…`). Only ever
/// built after an explicit action by the person.
class KeyDisplay extends StatefulWidget {
  const KeyDisplay({super.key, required this.value, this.qrData});

  final String value;
  final String? qrData;

  @override
  State<KeyDisplay> createState() => _KeyDisplayState();
}

class _KeyDisplayState extends State<KeyDisplay> {
  bool _copied = false;

  Future<void> _copy() async {
    await Clipboard.setData(ClipboardData(text: widget.value));
    if (!mounted) return;
    setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            color: scheme.tertiaryContainer,
            borderRadius: BorderRadius.circular(12),
          ),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Icon(
                Icons.warning_amber_rounded,
                color: scheme.onTertiaryContainer,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Text(
                  keyWarning,
                  style: TextStyle(color: scheme.onTertiaryContainer),
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            border: Border.all(color: scheme.outlineVariant),
            borderRadius: BorderRadius.circular(12),
          ),
          child: SelectableText(
            widget.value,
            key: const ValueKey('key-text'),
            style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
          ),
        ),
        Align(
          alignment: Alignment.centerRight,
          child: TextButton.icon(
            onPressed: _copy,
            icon: const Icon(Icons.copy, size: 18),
            label: Text(_copied ? 'Copied' : 'Copy'),
          ),
        ),
        if (widget.qrData case final qr?) ...[
          const SizedBox(height: 8),
          Center(
            child: Semantics(
              label: 'QR code to join this account',
              child: Container(
                color: Colors.white,
                padding: const EdgeInsets.all(8),
                child: QrImageView(
                  data: qr,
                  size: 220,
                  errorCorrectionLevel: QrErrorCorrectLevel.M,
                  backgroundColor: Colors.white,
                ),
              ),
            ),
          ),
        ],
      ],
    );
  }
}
