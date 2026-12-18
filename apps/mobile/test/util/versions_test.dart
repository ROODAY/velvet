import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/util/versions.dart';

void main() {
  test('olderSide', () {
    expect(olderSide('0.10.0', '0.10.0'), isNull);
    expect(olderSide('0.10.0', '0.10.1'), OlderSide.app);
    expect(olderSide('0.9.1', '0.10.0'), OlderSide.app);
    expect(olderSide('1.0.0', '0.10.9'), OlderSide.server);
    expect(olderSide('0.11.0-rc.1', '0.11.0'), OlderSide.app);
    expect(olderSide('0.10.0', 'unknown'), isNull);
  });
}
