import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/util/date_labels.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

void main() {
  tzdata.initializeTimeZones();
  final la = tz.getLocation('America/Los_Angeles');
  DateTime at(String iso) => DateTime.parse(iso);
  WhenDto day(String d) => WhenDto.allDay(d);
  WhenDto time(String iso) =>
      WhenDto.at(DateTime.parse(iso).millisecondsSinceEpoch);

  // 2026-12-03 is a Thursday. 20:00Z is noon in Los Angeles (PST).
  final noon = at('2026-12-03T20:00:00Z');

  test('mediumDateLabel and fullDateLabel', () {
    expect(mediumDateLabel(2027, 1, 5), 'Jan 5, 2027');
    expect(mediumDateLabel(2026, 12, 4), 'Dec 4, 2026');
    expect(mediumDateLabel(2028, 2, 29), 'Feb 29, 2028');
    expect(fullDateLabel(2026, 12, 4), 'Friday, December 4, 2026');
    expect(fullDateLabel(2028, 2, 29), 'Tuesday, February 29, 2028');
    expect(fullDateLabel(2027, 1, 1), 'Friday, January 1, 2027');
  });

  group('whenLabel', () {
    final cases = <(String, WhenDto, DateTime, String, String)>[
      ('today', day('2026-12-03'), noon, 'America/Los_Angeles', 'Today'),
      ('tomorrow', day('2026-12-04'), noon, 'America/Los_Angeles', 'Tomorrow'),
      (
        'yesterday',
        day('2026-12-02'),
        noon,
        'America/Los_Angeles',
        'Yesterday',
      ),
      (
        'weekday within 6 days',
        day('2026-12-05'),
        noon,
        'America/Los_Angeles',
        'Saturday',
      ),
      (
        '6 days ahead is still a weekday',
        day('2026-12-09'),
        noon,
        'America/Los_Angeles',
        'Wednesday',
      ),
      (
        '7 days ahead uses the date',
        day('2026-12-10'),
        noon,
        'America/Los_Angeles',
        'Thu, Dec 10',
      ),
      (
        'older than yesterday uses the date',
        day('2026-11-30'),
        noon,
        'America/Los_Angeles',
        'Mon, Nov 30',
      ),
      (
        'other year',
        day('2027-12-07'),
        noon,
        'America/Los_Angeles',
        'Dec 7, 2027',
      ),
      (
        'earlier year',
        day('2025-12-07'),
        noon,
        'America/Los_Angeles',
        'Dec 7, 2025',
      ),
      (
        'timed today',
        time('2026-12-04T02:00:00Z'),
        noon,
        'America/Los_Angeles',
        'Today, 6:00 PM',
      ),
      (
        'timed far away',
        time('2026-12-23T17:00:00Z'),
        noon,
        'America/Los_Angeles',
        'Wed, Dec 23, 9:00 AM',
      ),
      (
        'noon and midnight',
        time('2026-12-04T08:00:00Z'),
        noon,
        'America/Los_Angeles',
        'Tomorrow, 12:00 AM',
      ),
      (
        '12 pm',
        time('2026-12-03T20:00:00Z'),
        noon,
        'America/Los_Angeles',
        'Today, 12:00 PM',
      ),
      (
        'tz decides the day',
        day('2026-12-04'),
        at('2026-12-04T03:00:00Z'),
        'Asia/Tokyo',
        'Today',
      ),
      (
        'tz decides the day (LA)',
        day('2026-12-04'),
        at('2026-12-04T03:00:00Z'),
        'America/Los_Angeles',
        'Tomorrow',
      ),
      (
        'new year is tomorrow',
        day('2027-01-01'),
        at('2026-12-31T20:00:00Z'),
        'America/Los_Angeles',
        'Tomorrow',
      ),
      (
        'weekday across the year',
        day('2027-01-05'),
        at('2026-12-31T20:00:00Z'),
        'America/Los_Angeles',
        'Tuesday',
      ),
      (
        'date across the year',
        day('2027-01-09'),
        at('2026-12-31T20:00:00Z'),
        'America/Los_Angeles',
        'Jan 9, 2027',
      ),
      (
        'yesterday across the year',
        day('2026-12-31'),
        at('2027-01-01T20:00:00Z'),
        'America/Los_Angeles',
        'Yesterday',
      ),
      (
        'day before DST is tomorrow',
        day('2026-03-08'),
        at('2026-03-07T20:00:00Z'),
        'America/Los_Angeles',
        'Tomorrow',
      ),
      (
        'before the jump',
        time('2026-03-08T09:30:00Z'),
        at('2026-03-08T09:00:00Z'),
        'America/Los_Angeles',
        'Today, 1:30 AM',
      ),
      (
        'after the jump',
        time('2026-03-08T10:30:00Z'),
        at('2026-03-08T09:00:00Z'),
        'America/Los_Angeles',
        'Today, 3:30 AM',
      ),
      (
        'evening of the DST day',
        time('2026-03-09T02:00:00Z'),
        at('2026-03-07T20:00:00Z'),
        'America/Los_Angeles',
        'Tomorrow, 7:00 PM',
      ),
      (
        'day after DST is two days on',
        day('2026-03-09'),
        at('2026-03-07T20:00:00Z'),
        'America/Los_Angeles',
        'Monday',
      ),
      (
        'after fall back',
        time('2026-11-01T10:30:00Z'),
        at('2026-10-31T20:00:00Z'),
        'America/Los_Angeles',
        'Tomorrow, 2:30 AM',
      ),
    ];
    for (final (name, w, now, zone, want) in cases) {
      test(name, () => expect(whenLabel(w, now, tz.getLocation(zone)), want));
    }
  });

  group('deadlineLabel', () {
    const cases = {
      '2026-12-03': 'Due today',
      '2026-12-04': 'Due tomorrow',
      '2026-12-02': 'Due yesterday',
      '2026-12-07': 'Due Monday',
      '2026-12-20': 'Due Sun, Dec 20',
      '2027-02-01': 'Due Feb 1, 2027',
    };
    cases.forEach((d, want) {
      test(d, () => expect(deadlineLabel(d, noon, la), want));
    });
  });

  test('completedLabel formats the completion day in the zone', () {
    int ms(String iso) => DateTime.parse(iso).millisecondsSinceEpoch;
    expect(
      completedLabel(ms('2026-12-03T20:00:00Z'), la),
      'Completed: Thu, Dec 3',
    );
    // 02:00Z on Dec 4 is still Dec 3 in Los Angeles.
    expect(
      completedLabel(ms('2026-12-04T02:00:00Z'), la),
      'Completed: Thu, Dec 3',
    );
    expect(
      completedLabel(ms('2026-12-04T02:00:00Z'), tz.UTC),
      'Completed: Fri, Dec 4',
    );
  });

  test('nextLabel prefixes the when label', () {
    expect(nextLabel(day('2026-12-04'), noon, la), 'Next: Tomorrow');
    expect(
      nextLabel(time('2026-12-04T17:00:00Z'), noon, la),
      'Next: Tomorrow, 9:00 AM',
    );
  });

  // A WhenDto.at is always a valid instant, so only the date forms can be malformed.
  test('malformed values show nothing instead of throwing', () {
    expect(whenLabel(day('2026-13-45'), noon, la), '');
    expect(whenLabel(day('garbage'), noon, la), '');
    expect(whenLabel(day(''), noon, la), '');
    expect(deadlineLabel('nope', noon, la), '');
  });

  test('todayYmd and addDays', () {
    expect(todayYmd(at('2026-12-04T03:00:00Z'), la), '2026-12-03');
    expect(
      todayYmd(at('2026-12-04T03:00:00Z'), tz.getLocation('Asia/Tokyo')),
      '2026-12-04',
    );
    expect(addDays('2026-12-31', 1), '2027-01-01');
    expect(addDays('2026-03-01', -1), '2026-02-28');
  });

  group('relativeTime', () {
    final now = DateTime.utc(2026, 12, 3, 15).millisecondsSinceEpoch;
    String ago(int ms) => relativeTime(now - ms, now, tz.UTC);
    test(
      'says just now under a minute (and for clock skew into the future)',
      () {
        expect(ago(0), 'just now');
        expect(ago(59999), 'just now');
        expect(ago(-5000), 'just now');
      },
    );
    test('counts minutes under an hour', () {
      expect(ago(60000), '1 min ago');
      expect(ago(5 * 60000), '5 min ago');
      expect(ago(59 * 60000 + 59000), '59 min ago');
    });
    test('counts hours under a day', () {
      expect(ago(3600000), '1 hr ago');
      expect(ago(2 * 3600000 + 1), '2 hr ago');
      expect(ago(23 * 3600000 + 59 * 60000), '23 hr ago');
    });
    test('falls back to a date, with the year when it is not this year', () {
      expect(ago(24 * 3600000), 'Dec 2');
      expect(
        relativeTime(
          DateTime.utc(2026, 1, 5, 12).millisecondsSinceEpoch,
          now,
          tz.UTC,
        ),
        'Jan 5',
      );
      expect(
        relativeTime(
          DateTime.utc(2025, 12, 30, 12).millisecondsSinceEpoch,
          now,
          tz.UTC,
        ),
        'Dec 30, 2025',
      );
    });
    test('uses the given zone for the date', () {
      expect(
        relativeTime(
          DateTime.utc(2026, 11, 1, 23, 30).millisecondsSinceEpoch,
          now,
          tz.getLocation('Asia/Tokyo'),
        ),
        'Nov 2',
      );
    });
  });

  test('headingLabel', () {
    const today = '2026-12-16';
    String l(HeadingDto h) => headingLabel(h, today);
    expect(l(const HeadingDto.past()), 'Past');
    expect(l(const HeadingDto.today()), 'Today');
    expect(l(const HeadingDto.tomorrow()), 'Tomorrow');
    expect(l(const HeadingDto.noDate()), 'No date');
    expect(l(const HeadingDto.noDeadline()), 'No deadline');
    expect(l(HeadingDto.on_('2026-12-19')), 'Sat, Dec 19');
    expect(l(HeadingDto.on_('2027-01-02')), 'Sat, Jan 2, 2027');
    expect(l(const HeadingDto.priority('H')), 'High');
    expect(l(const HeadingDto.priority('M')), 'Medium');
    expect(l(const HeadingDto.priority('L')), 'Low');
    expect(l(const HeadingDto.priority('later')), 'later');
    expect(l(const HeadingDto.priority()), 'No priority');
  });
}
