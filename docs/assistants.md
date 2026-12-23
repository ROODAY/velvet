# Let an assistant work on your tasks

An AI assistant that can run commands on your computer can read and change your tasks with the `velvet` command line app. This guide shows one use: it proposes a priority for each task, you decide, and it applies what you approved.

> **What the assistant reads goes to its provider, unencrypted.** Velvet's encryption covers the way between your devices. It ends where a program on your device reads your tasks and sends them on. If a list shouldn't leave your devices, don't let the assistant read it: name the lists it may open, as below.

## Set up

Install the command line app and sign in, as in the [README](../README.md#command-line). Check that `velvet lists` shows your lists.

The assistant uses the same data as you, with the same rights: it can also edit and delete. Have it ask before each change, or keep its permission prompts on. `velvet undo` takes back the last change.

## The commands it needs

| Command | What it does |
|---|---|
| `velvet sync` | Gets the latest changes, and sends yours |
| `velvet --json lists` | The lists, with how many tasks are open |
| `velvet --json show Work` | One list's tasks (`show` alone is My Tasks) |
| `velvet --json agenda` | Everything with a date or deadline, by day |
| `velvet --json search passport` | Open tasks with that word in the title |
| `velvet --json search --priority none --tag errand` | Open tasks without a priority, tagged `errand`. Both can be repeated to find any of several, and the words are optional with either |
| `velvet --json tags` | Every tag, with how many tasks have it |
| `velvet edit <id> --priority H` | Sets a priority: `H`, `M` or `L` |
| `velvet edit <id> --no-priority` | Removes it |
| `velvet edit <id> --tag errand --no-tag phone` | Adds a tag and removes another. Both can be repeated, and `velvet add` takes `--tag` too |
| `velvet tags rename errand shopping` | Renames a tag on every task. Add `--merge` if the new name is a tag already |
| `velvet tags delete errand` | Removes a tag from every task. The tasks stay |
| `velvet sort Work priority` | Sorts a list by priority (`velvet sort --starred priority` sorts Starred) |

In the JSON each task has its `id`, `title`, `details`, `when` (its date), `deadline`, `starred`, `priority`, `tags` and `created` (when it was added). `<id>` can be the first characters of the id, if no other task starts with them.

## Ask for priorities

Paste this, with your own lists in it:

```text
Use the `velvet` command to help me set priorities on my tasks.

1. Run `velvet sync`, then read these lists with `velvet --json show <list>`: Work, Home.
   Don't open any other list.
2. Propose H, M or L for each open task, or no priority. Look at deadlines, dates and how
   long ago the task was created. Show me a table: title, list, priority, and the reason
   in a few words.
3. Wait. I'll say what to change. Don't change any task before I approve.
4. Then set each approved priority with `velvet edit <id> --priority <H|M|L>`, run
   `velvet sync`, and tell me what you changed.
```

## Where priorities show

A priority is Taskwarrior's own `priority`, so it counts in `task next` if you [use Taskwarrior](self-hosting.md#taskwarrior). The web and Android apps show it under the task's title from 0.13.0, and can sort a list by it. `velvet show` has it after the title, as `[High]`.
