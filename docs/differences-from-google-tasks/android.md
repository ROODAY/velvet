# Android app: differences from Google Tasks

What the Flutter app (`apps/mobile`) still does differently from Google Tasks for Android, and why. Reference: the
observed checklist and screenshots from 2026-12-04 (emulator, API 36). Each line is what Google does / what Prio does /
why. "Deliberate" means we chose it; "cost" means not worth the effort now.

## Home

- Top right: Google shows the account avatar. Prio shows a Settings gear. Prio has no accounts. Deliberate.
- Top left: a sync icon (synced, syncing, offline, error), as in the web app. A tap syncs; holding it shows the status
  in words. A sync problem that needs the person also shows as a red line above the tabs, which opens Settings.
  Deliberate (Prio's own sync).
- The app opens on the last opened list, or on the list chosen under Settings > Open on (the Agenda and Starred
  included). Deliberate.
- Search: Google Tasks has none. Velvet has a search button left of Settings that opens a full-screen search with
  filter chips (status, title or details, lists, priority, tags), results grouped by list. Velvet's own (0.11.0).
- Agenda tab, before Starred: every dated task from every list by day, like Google Calendar's Schedule view. Google
  Tasks has none. No adding there (a new task needs a list) and no dragging. Velvet's own (0.11.0).
- Empty states (list, Starred): Google shows an illustration. Prio shows a stock icon in a tinted circle with the same
  title and body text. No artwork. Deliberate (branding/artwork).
- Starred tab: a sort button as in Google (Starred recently, Date, Deadline, Priority, Title; no My order, as there is no order
  across lists), synced through the core's `SetStarredSort`. No list menu: Starred can't be renamed or deleted.
- Drag and drop works inside one list only. Google also lets a row be dragged to another list's tab. Prio moves tasks
  between lists with the detail screen's "Move task to" sheet. Cost.
- The reorderable list is lazy; rows that are not built yet have no estimated height, so a drag across a very long list
  uses the nearest built row for its drop target. Google has no such limit we could see. Performance ruling (Task 10b).
- Completed rows show no star, as in Google (not a difference, noted to save a re-check).
- Priority and tags on the line under a title, with the date and deadline: a coloured flag with High, Medium or Low (an
  outlined grey one with its own text for a priority of the user's own from Taskwarrior), then `#tag` for each tag.
  Completed rows show neither. In a row a tap on a tag opens the task, like the rest of the row, and there is no control
  to set the priority there. Google Tasks has neither. Velvet's own (0.13.0).

## Add sheet, detail and dialogs

- Web addresses (http and https) in an opened task's title and details are links. A tap opens one while the field isn't
  being edited; once it is, a tap places the cursor. In the list rows they are plain text. Deliberate.
- Adding from Starred offers the lists, starting at My Tasks. Deliberate.
- Priority is set on the task's page or with the flag in the add sheet. Tags are added on the task's page, in a picker; a
  tap on one there searches for it. "Edit tags", in the picker and in a list's menu, renames or deletes a tag on every
  task, after Google Keep's "Edit labels". Velvet's own (0.13.0).
- Date/time dialog: Google is a custom ~300dp dialog. Prio is built from the stock calendar grid inside a custom dialog
  (month title centred, arrows, dividers, text buttons). The match is close, not pixel exact. Library limit.
- Time picker: Google's is the stock Material time picker with its own AM/PM styling (two pill buttons, "09" hour).
  Prio uses Flutter's stock picker: hour shows "9", AM/PM is a stacked segmented control, and the dialog is wider.
  Library limit.
- Deadline icon: Google draws a target with a check. Prio uses `Icons.ads_click`, the closest stock icon. Cost (a custom
  icon asset).
- Leaving the Repeats page with the back arrow: Google discards the whole date dialog. Prio returns to the date dialog
  with the user's date choice kept, since discarding it looks like data loss. Deliberate.
- Unset time on the Repeats page: Google's placeholder text was not captured. Prio shows "Set time". Guess.
- Repeats page, monthly rules: Google offers dropdowns ("Day N", "First/Second/... weekday"). Prio shows two fixed
  options derived from the start date ("Day 4", "the 1st Friday") with no extra choices. The engine model derives these
  from the start date. Cost.
- Repeats page, "Ends on" default: Google shows start + 3 months + 1 day (Dec 4 -> Mar 5). Prio uses start + 3 months
  (Mar 4). The "After" default (13) and weekly default match. Brief ruling.
- Changing "Starts" on the Repeats page moves untouched automatic values (weekday, ends-on) to the new start. Google's
  behaviour here was not observed. Ruling (Task 13c).
- Dates and times are English only (hard-coded in `util/date_labels.dart`). Google follows the device language. A
  localisation pass is later work. Ruling (Task 13b).

## Lists, menus and sheets

- Matches Google (not a difference): "Delete all completed tasks" shows an Undo snackbar with no confirm dialog.

## Settings and onboarding

- Settings: Google has only "Notifications" (opens system settings) and "Theme". Prio adds sync (status, sync now,
  show key, turn on/off), the reminder time for date-only tasks, import from Google Takeout, export, and a Permissions
  page. Deliberate (Prio's own features).
- Theme names: "System default", "Light", "Dark", as in Google.
- Welcome: Google has two illustrated intro pages ("Welcome to Tasks", "Don't miss a thing") and a "Got it" that asks
  for notification permission. Prio has one text-only page with the sync-key choices (create key, join, this device
  only). Notification permission is asked when the user leaves it. Deliberate (Prio needs the sync choice).
- Branding and artwork: app icon, name and illustrations are Prio's own. Deliberate.

## Motion and date headings

- Rows slide when a task is added, completed, moved or changed by a sync, with the web's timings (300 ms to add, a 500 ms stay then a 150 ms close for a completed task, 150 ms for moves), measured on Google Tasks. Google's exact curves and the editor-sheet transitions were not measured; Prio uses the `ease` curve everywhere. Guess.
- Moving a task to another list (in the detail screen) shows no "moved" message, and going back leaves you on the list you came from while its gap closes. The web keeps its "Task moved to..." snackbar with Undo. Deliberate (the owner called it clutter).
- Date headings (Past, Today, Tomorrow, one per later date, No date) follow what Google shows for the date sort. Google's deadline sort was observed only for "No deadline", so Prio's deadline groups are inferred from the date sort. Guess.
- With Remove animations on (the system setting), every slide is off. Google's behaviour was not observed.
- Speed of scrolling very long lists with the slides was checked on the web only; the emulator pass covers Android.

## Notifications

- Date-only tasks remind at a default time of 9:00, configurable in Settings. Google's time for date-only tasks was
  not observed (it needs waiting until morning). Guess; setting is Off-able.
- The Reschedule chooser follows Google (Later today (5 PM), Tomorrow, Next week, Custom) and hides "Later today" after
  5 PM. Whether Google hides it was not observed.
- Channels: Google has three (Timed, Due, Overdue; Overdue is hidden as unused). Velvet has Timed, Due and Keep
  reminding.
- Keep reminding: a task can remind again every 5, 15, 30 or 60 minutes until it is done, set in the date dialog. Google
  reminds once. A repeat that was missed stops when the list moves on to its next occurrence. On a phone that's asleep,
  Android allows an app one such alarm in about nine minutes, so every 5 minutes is slower then. Velvet's own (0.12.0).
- Prio prefixes late reminders with "Late: ". Google's late marker was not observed.

## Home screen widgets

- List: as Google's (the list's name opens a chooser, "+", the circle completes, a row opens the task). Velvet's also
  shows the date, and subtasks under their parent; the star shows only on starred tasks and can't be tapped. Deliberate.
  Priority and tags are on the line under the title; without room the tags are cut first, then the priority's word, and
  the flag stays. A list sorted by priority has its headings (0.13.0).
- Agenda: Google Tasks has none. It follows Google Calendar's schedule widget, with Velvet's Agenda in it: past tasks are
  listed one by one, the circle completes, and a repeat shows only its current occurrence. Velvet's own (0.12.0).
  Priority and tags as in the List widget (0.13.0).
- New task: opens the add sheet in the app, on My Tasks.

## Not in scope for phase 3

- Google account sign-in, multiple accounts, sharing/assigning, and Google Calendar links.
- Wear, and tablet/foldable layouts.
- Voice input and suggestions.

## Test coverage note

Goldens (`apps/mobile/test/goldens`) pin Prio's current look; they are not a comparison with Google. They are
generated on Windows and excluded from CI (`--exclude-tags golden`).
