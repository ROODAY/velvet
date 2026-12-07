/// The current time, injectable so tests can move it.
class Clock {
  const Clock();

  DateTime now() => DateTime.now();
}
