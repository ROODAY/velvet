import 'package:flutter/widgets.dart';
import 'package:velvet/src/ui/device_io.dart';

/// A [DeviceIo] that answers from scripted values and records what was shared.
class FakeDeviceIo implements DeviceIo {
  String? scanned;
  String? picked;
  Object? pickError;
  final List<({String name, String json})> shared = [];
  final List<Uri> opened = [];

  @override
  Future<String?> scanQr(BuildContext context) async => scanned;

  @override
  Future<String?> pickJson() async {
    final e = pickError;
    if (e != null) throw e;
    return picked;
  }

  @override
  Future<void> shareFile(String fileName, String json) async =>
      shared.add((name: fileName, json: json));

  @override
  Future<void> openUrl(Uri url) async => opened.add(url);
}
