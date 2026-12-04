import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:path_provider/path_provider.dart';

import 'src/core/engine.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await initRust();
  final support = await getApplicationSupportDirectory();
  final dir = Directory('${support.path}/prio')..createSync(recursive: true);
  final tz = (await FlutterTimezone.getLocalTimezone()).identifier;
  final engine = RustEngineApi();
  await engine.open(dir.path, tz);
  runApp(PrioApp(engine: engine));
}

class PrioApp extends StatelessWidget {
  final EngineApi engine;
  const PrioApp({super.key, required this.engine});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Prio',
      theme: ThemeData(colorSchemeSeed: Colors.indigo, useMaterial3: true),
      home: const Scaffold(body: Center(child: Text('Prio'))),
    );
  }
}
