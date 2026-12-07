import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../state/settings.dart';
import '../../state/sync_controller.dart';
import '../../util/date_labels.dart';
import '../common/run_command.dart';
import '../common/undo_snackbar.dart';
import '../onboarding/key_display.dart';
import '../scope.dart';
import '../theme.dart';

String _plural(int n, String one) => '$n $one${n == 1 ? '' : 's'}';

/// The web's wording for an import report.
String importReportText(ImportReportDto r) {
  final summary =
      '${_plural(r.listsCreated, 'list')} created, '
      '${_plural(r.tasksCreated, 'task')} created, '
      '${_plural(r.tasksUpdated, 'task')} updated, ${r.skipped} skipped';
  return r.repeats.isEmpty
      ? summary
      : '$summary\nRe-create these repeats by hand: ${r.repeats.join(', ')}';
}

/// A settings row: the text starts at 72dp (under the app-bar title), the
/// title in medium weight; an [icon] sits in the 72dp leading slot.
class SettingsTile extends StatelessWidget {
  const SettingsTile({
    super.key,
    required this.title,
    this.subtitle,
    this.icon,
    this.onTap,
    this.enabled = true,
    this.trailing,
  });

  final String title;
  final String? subtitle;
  final IconData? icon;
  final VoidCallback? onTap;
  final bool enabled;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    return ListTile(
      enabled: enabled,
      contentPadding: const EdgeInsetsDirectional.only(start: 16, end: 16),
      minLeadingWidth: 40,
      horizontalTitleGap: 16,
      leading: SizedBox(width: 40, child: icon == null ? null : Icon(icon)),
      title: Text(title, style: const TextStyle(fontWeight: FontWeight.w500)),
      subtitle: subtitle == null ? null : Text(subtitle!),
      trailing: trailing,
      onTap: onTap,
    );
  }
}

class SettingsScreen extends StatefulWidget {
  const SettingsScreen({super.key});

  @override
  State<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends State<SettingsScreen> {
  bool _busy = false;

  @override
  Widget build(BuildContext context) {
    final scope = PrioScope.of(context);
    final page = cardColor(Theme.of(context).colorScheme);
    return Scaffold(
      backgroundColor: page,
      appBar: AppBar(backgroundColor: page, title: const Text('Settings')),
      body: ListenableBuilder(
        listenable: Listenable.merge([scope.settings, scope.sync]),
        builder: (context, _) {
          final synced = scope.settings.mode == DeviceMode.synced;
          return ListView(
            children: [
              if (synced) ..._syncSection(scope) else ..._localSection(scope),
              const SizedBox(height: 16),
              ..._reminders(scope),
              ..._theme(scope),
              const SizedBox(height: 16),
              ..._data(scope),
              const SizedBox(height: 16),
              SettingsTile(
                title: 'Permissions',
                subtitle: 'Notifications and alarms',
                onTap: scope.hooks.onOpenPermissions,
              ),
            ],
          );
        },
      ),
    );
  }

  // ---- Sync ----

  List<Widget> _localSection(PrioScope scope) => [
    SettingsTile(
      title: 'Turn on sync',
      subtitle: 'Sync is off on this device. Your tasks are stored only here.',
      onTap: () => _turnOn(context),
    ),
  ];

  Future<void> _turnOn(BuildContext context) async {
    final go = await showDialog<String>(
      context: context,
      builder: (context) => SimpleDialog(
        title: const Text('Turn on sync'),
        children: [
          SimpleDialogOption(
            onPressed: () => Navigator.pop(context, '/pair/create'),
            child: const Text('Create new key'),
          ),
          SimpleDialogOption(
            onPressed: () => Navigator.pop(context, '/pair/join'),
            child: const Text('Join with existing key'),
          ),
        ],
      ),
    );
    if (go != null && context.mounted) context.push(go);
  }

  List<Widget> _syncSection(PrioScope scope) {
    final sync = scope.sync;
    final last = sync.lastSynced;
    final since = last == null
        ? 'Not synced yet'
        : 'Last synced ${relativeTime(last.millisecondsSinceEpoch, scope.clock.now().millisecondsSinceEpoch, tz.local)}';
    final status = switch (sync.status) {
      SyncStatus.local || SyncStatus.idle => 'Up to date',
      SyncStatus.syncing => 'Syncing…',
      SyncStatus.offline => 'Offline',
      SyncStatus.rejected => "The sync server rejected this device's key",
      SyncStatus.error => "Couldn't sync",
    };
    return [
      SettingsTile(title: status, subtitle: since),
      SettingsTile(
        icon: Icons.sync,
        title: 'Sync now',
        enabled: sync.status != SyncStatus.syncing,
        onTap: () => sync.syncNow(),
      ),
      SettingsTile(
        icon: Icons.key,
        title: 'Show key',
        onTap: () => _showKey(scope),
      ),
      SettingsTile(
        icon: Icons.sync_disabled,
        title: 'Turn off sync on this device',
        onTap: () => _turnOff(scope),
      ),
    ];
  }

  Future<void> _showKey(PrioScope scope) async {
    final messenger = ScaffoldMessenger.of(context);
    final String? key = await _readKey(scope);
    if (!mounted) return;
    if (key == null) {
      showNote(messenger, 'There is no key on this device');
      return;
    }
    await showDialog<void>(
      context: context,
      // Not an AlertDialog: its intrinsic sizing can't lay out the QR code.
      builder: (context) => Dialog(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(24, 24, 24, 12),
                child: Text(
                  'Sync key',
                  style: Theme.of(context).textTheme.headlineSmall,
                ),
              ),
              Flexible(
                child: SingleChildScrollView(
                  padding: const EdgeInsets.symmetric(horizontal: 24),
                  child: KeyDisplay(value: key, qr: true),
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(24, 8, 24, 12),
                child: Align(
                  alignment: Alignment.centerRight,
                  child: TextButton(
                    onPressed: () => Navigator.pop(context),
                    child: const Text('Hide key'),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Future<String?> _readKey(PrioScope scope) async {
    try {
      return await scope.keys.read();
    } on Object {
      // Not the error text: it could reach a key through a platform error.
      return null;
    }
  }

  Future<void> _turnOff(PrioScope scope) async {
    final sure = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Turn off sync on this device?'),
        content: const Text(
          'Tasks stay on this device and on the server. This device stops '
          'syncing until you turn sync on again with your key.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Turn off sync'),
          ),
        ],
      ),
    );
    if (sure != true || !mounted) return;
    final messenger = ScaffoldMessenger.of(context);
    try {
      await scope.keys.clear();
    } on Object {
      showNote(messenger, "Couldn't turn off sync");
      return;
    }
    // lastClientId stays: a later join can tell the same account from another.
    scope.settings.mode = DeviceMode.local;
  }

  // ---- Reminders and theme ----

  List<Widget> _reminders(PrioScope scope) {
    final minutes = scope.settings.reminderMinutes;
    final label = minutes == null
        ? 'Off'
        : MaterialLocalizations.of(context).formatTimeOfDay(
            TimeOfDay(hour: minutes ~/ 60, minute: minutes % 60),
          );
    return [
      SettingsTile(
        title: 'Reminder time for tasks without a time',
        subtitle: label,
        onTap: () => _pickReminder(scope),
      ),
    ];
  }

  Future<void> _pickReminder(PrioScope scope) async {
    final current = scope.settings.reminderMinutes;
    final choice = await showDialog<String>(
      context: context,
      builder: (context) => SimpleDialog(
        title: const Text('Reminder time for tasks without a time'),
        children: [
          SimpleDialogOption(
            onPressed: () => Navigator.pop(context, 'time'),
            child: const Text('Choose a time'),
          ),
          SimpleDialogOption(
            onPressed: () => Navigator.pop(context, 'off'),
            child: const Text('Off'),
          ),
        ],
      ),
    );
    if (!mounted || choice == null) return;
    if (choice == 'off') {
      scope.settings.reminderMinutes = null;
      return;
    }
    final base = current ?? defaultReminderMinutes;
    final t = await showTimePicker(
      context: context,
      initialTime: TimeOfDay(hour: base ~/ 60, minute: base % 60),
    );
    if (t != null) scope.settings.reminderMinutes = t.hour * 60 + t.minute;
  }

  List<Widget> _theme(PrioScope scope) {
    String name(ThemeChoice c) => switch (c) {
      ThemeChoice.system => 'System default',
      ThemeChoice.light => 'Light',
      ThemeChoice.dark => 'Dark',
    };
    return [
      SettingsTile(
        title: 'Theme',
        subtitle: name(scope.settings.theme),
        onTap: () async {
          final picked = await showDialog<ThemeChoice>(
            context: context,
            builder: (context) => SimpleDialog(
              title: const Text('Theme'),
              children: [
                for (final c in ThemeChoice.values)
                  SimpleDialogOption(
                    onPressed: () => Navigator.pop(context, c),
                    child: Text(name(c)),
                  ),
              ],
            ),
          );
          if (picked != null) scope.settings.theme = picked;
        },
      ),
    ];
  }

  // ---- Data ----

  List<Widget> _data(PrioScope scope) => [
    SettingsTile(
      icon: Icons.file_upload_outlined,
      title: 'Import Google Tasks',
      subtitle: 'From a Google Takeout .json file',
      enabled: !_busy,
      onTap: () => _import(scope),
    ),
    SettingsTile(
      icon: Icons.file_download_outlined,
      title: 'Export',
      subtitle: 'All tasks as a .json file',
      enabled: !_busy,
      onTap: () => _export(scope),
    ),
  ];

  Future<void> _import(PrioScope scope) async {
    final messenger = ScaffoldMessenger.of(context);
    setState(() => _busy = true);
    try {
      final String? json;
      try {
        json = await scope.io.pickJson();
      } on Object {
        showNote(messenger, "Couldn't open that file");
        return;
      }
      if (json == null) return;
      final out = await runCommand(
        scope,
        CommandDto.importGoogle(json: json),
        failed: (_) => showNote(messenger, "Couldn't import that file"),
      );
      if (out is CommandOutputDto_Import) {
        showNote(messenger, importReportText(out.field0));
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _export(PrioScope scope) async {
    final messenger = ScaffoldMessenger.of(context);
    setState(() => _busy = true);
    try {
      final out = await scope.engine.exec(const CommandDto.exportJson());
      if (out is! CommandOutputDto_Export) {
        showNote(messenger, "Couldn't export");
        return;
      }
      final d = scope.clock.now();
      String two(int n) => n.toString().padLeft(2, '0');
      final name = 'prio-export-${d.year}-${two(d.month)}-${two(d.day)}.json';
      await scope.io.shareFile(name, out.field0);
    } on PrioException {
      showNote(messenger, "Couldn't export");
    } on Object {
      showNote(messenger, "Couldn't export");
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }
}
