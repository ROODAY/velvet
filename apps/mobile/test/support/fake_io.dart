import 'package:flutter/widgets.dart';
import 'package:prio/src/ui/device_io.dart';

/// A [DeviceIo] that answers from scripted values and records what was shared.
class FakeDeviceIo implements DeviceIo {
  String? scanned;
  String? picked;
  Object? pickError;
  final List<({String name, String json})> shared = [];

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
}
