import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/util/host.dart';

void main() {
  test('hostOf gives the host and port only', () {
    expect(hostOf('https://new.example.com/sync'), 'new.example.com');
    expect(hostOf('http://10.0.2.2:8080'), '10.0.2.2:8080');
  });
}
