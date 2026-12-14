import 'dart:convert';
import 'dart:io';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:path_provider/path_provider.dart';
import 'package:share_plus/share_plus.dart';
import 'package:url_launcher/url_launcher.dart';

import 'onboarding/qr_scan_screen.dart';

/// The platform pieces the screens use: camera, file picker, share sheet.
/// Tests replace it.
abstract class DeviceIo {
  /// Opens the camera and returns the first QR code's text; null if the person
  /// backed out.
  Future<String?> scanQr(BuildContext context);

  /// Lets the person pick a `.json` file and returns its text; null if they
  /// backed out.
  Future<String?> pickJson();

  /// Writes [json] to a file called [fileName] and opens the share sheet.
  Future<void> shareFile(String fileName, String json);

  /// Opens [url] in the person's browser. Throws when it can't be opened.
  Future<void> openUrl(Uri url);
}

class PlatformIo implements DeviceIo {
  const PlatformIo();

  @override
  Future<String?> scanQr(BuildContext context) => Navigator.of(
    context,
  ).push<String>(MaterialPageRoute(builder: (_) => const QrScanScreen()));

  @override
  Future<String?> pickJson() async {
    final file = await FilePicker.pickFile(
      type: FileType.custom,
      allowedExtensions: const ['json'],
    );
    if (file == null) return null;
    return utf8.decode(await file.readAsBytes());
  }

  @override
  Future<void> shareFile(String fileName, String json) async {
    final dir = await getTemporaryDirectory();
    final file = File('${dir.path}/$fileName');
    await file.writeAsString(json);
    await SharePlus.instance.share(
      ShareParams(files: [XFile(file.path, mimeType: 'application/json')]),
    );
  }

  @override
  Future<void> openUrl(Uri url) async {
    final opened = await launchUrl(url, mode: LaunchMode.externalApplication);
    if (!opened) throw StateError("Couldn't open $url");
  }
}

/// Places where later work plugs in. Both default to doing nothing.
class AppHooks {
  const AppHooks({this.onLeftWelcome = _noop, this.onOpenPermissions = _noop});

  /// Called when the device mode leaves welcome (the person chose this
  /// device only, or a sign-in stored its account), however that happened.
  /// The notification-permission ask goes here.
  final VoidCallback onLeftWelcome;

  /// The Settings "Permissions" row was tapped.
  final VoidCallback onOpenPermissions;
}

void _noop() {}
