// Host side of `flutter drive` for the integration tests (used by the perf
// scenario, which needs --profile; `flutter test` cannot build profile).
import 'package:integration_test/integration_test_driver.dart';

Future<void> main() => integrationDriver();
