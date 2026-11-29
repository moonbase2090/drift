# Trigmark user guide

Trigmark compares your Hyprland and Omarchy configuration with the templates the installed `omarchy-settings` package ships, shows the difference file by file, and lets you keep your version, take upstream's, or merge the two. It never changes a configuration file until you confirm a plan, and every such change can be undone. A few commands write their own small files outside that plan; the [safety model](#safety-model) lists them. Trigmark is built for Omarchy 4.5 and reads the templates from `/usr/share/omarchy`.

This guide covers what is in the program today. The [command reference](cli.md) lists every command, the [bar widget](widget.md) page covers the status-bar module, and [input-map.md](input-map.md) lists every key and mouse target.

## What Trigmark tracks

Omarchy copies starter files from the package into your home once; after that they are yours. Trigmark maps each template to its live file (`config/<path>` to `~/.config/<path>`) and puts every file in exactly one state:

| Status | Meaning |
|---|---|
| unchanged | Your file equals the template. |
| upstream changed | You have not touched the file, but the template moved on, or both changed and the changes merge cleanly (the row says `merges cleanly`). |
| local override | You changed the file and the template did not. When the file differs from the template and no base is recorded, Trigmark cannot tell which side moved, so it is listed here with `base unknown`. |
| conflict | Both changed and at least one hunk overlaps, or the three-way merge cannot be computed because a side is not UTF-8 text or is larger than 1 MiB (when both sides differ from the base). |
| user-only | A file of yours in a directory that holds templates, with no template of its own. |
| missing | The template exists and your file does not (`deleted by you` when Trigmark knows any base for it: a reviewed one, a snapshot or the package cache). |

Every row carries a glyph and a word as well as a colour, so no state depends on colour alone. Only directories that contain at least one template are looked at; the rest of `~/.config` is never walked. Omarchy's `*.bak.<digits>` backups are grouped under one `backups (n)` row per directory. Symlinks are shown read-only, unreadable files are named, files that are not UTF-8 or are larger than 1 MiB show a hash instead of a diff, and files an app rewrites on its own (Chromium's `Default/Preferences`) carry a warning.

## How bases are found

A three-way comparison needs the **base**: the template as it was when you last looked. Trigmark looks for it in this order and tells you which one it used (the base provenance in `trigmark diff`, the tree summary and the diff header):

1. **reviewed**: the template as it was when you last resolved the file with Trigmark (keep mine records it for exactly this reason).
2. **snapshot**: the copy `trigmark snapshot --pre` takes of the template roots before each `omarchy-settings` upgrade.
3. **cache**: the previous package, read from pacman's package cache.
4. **none**: no base could be found.

Without a base, Trigmark compares your file with the template in two panes and cannot tell a change of yours from a change of upstream's. The row says `base unknown`, the diff opens as two panes (stacked below 100 columns), and `m` cannot merge it: Trigmark says "Nothing to do: <path> has no base to merge from".

**The first update.** On a fresh install there is no snapshot and the package cache holds no previous package, so most files start at `none`. The first time you resolve a file Trigmark records the template as its reviewed base, so from then on that file has an exact base. Install the pacman hooks (see [Package snapshot](../README.md#package-snapshot)) before the next upgrade and the files that differ from the template, and the files that are missing, get a snapshot base at the upgrade after that; a file identical to the template needs no base and stays at `(base: none)`.

## The review screen

Trigmark reads `omarchy/current/theme/colors.toml` under `$XDG_STATE_HOME`, using `~/.local/state` when the variable is empty, absent or relative. You can switch the active theme, replace its directory or edit its colors while a review is open. The screen updates without a keypress and keeps your selection, marks and scroll position. Missing or unreadable colors use the built-in dark palette.

A bare interactive launch plays about three seconds of motion and holds the final frame for one second. Any key opens the review immediately. To disable the animation, add `splash = false` above any `[[root]]` entries in `$XDG_CONFIG_HOME/trigmark/config.toml` (normally `~/.config/trigmark/config.toml`). Setting `TRIGMARK_REDUCED_MOTION` or `NO_COLOR` also disables it. Commands, help, version output, and pipes skip the animation. Graphite-capable terminals draw the wordmark in pixels. [Graphite wordmark capture](media/startup-graphite.png)

`trigmark` with no arguments opens the review screen. On the first launch after upgrading from Drift, Trigmark moves its existing configuration, data and state into their new directories. The review leaves the tracked Omarchy files untouched until you confirm a change. The header counts every status and doubles as the filter buttons, the tree lists every tracked file (it opens only as far as the first drifted or locally overridden one), and a summary pane shows the selected file's template, base and state.

| Key | Action |
|---|---|
| `j` `k`, Down, Up | move down and up |
| `g` `G`, Home, End | first and last row |
| PageDown, PageUp | half a pane down and up |
| `h` `l`, Left, Right | `h` and Left collapse an open folder, or go from a file or a collapsed folder to its parent; `l` and Right expand a folder, or go to the first child of an open one, and do nothing on a file |
| `Enter` | open the diff |
| `/` | search as you type |
| `1`–`6`, `0` | filter by status, clear the filter |
| `Space`, `a` | mark a file, mark everything in view |
| `o` `t` `m` | keep mine, take upstream, merge (act on the marked files or the selection) |
| `i` | ignore marked files, or the selection when nothing is marked. For a directory, target descendants matching the current search and status filter |
| Esc | clear the search, then the filter, then the marks |
| `H` | history |
| `u` | undo the newest transaction |
| `r` | rescan |
| `?` | help for the current screen |
| `:` | command palette: every action by name |
| `q` | quit |

`i` acts on marked files, or the selection when nothing is marked. On a directory, it ignores descendants that match the current search and status filter. Trigmark saves the paths in `ignored` under its state directory and rescans, so those files disappear from the tree. Their configuration files stay unchanged. To show a file again, remove its path from that list and press `r`. The list is at `~/.local/state/trigmark/ignored` by default.

Everything on the screen can be done with the mouse as well: click a row, double-click to open, click a status count to filter, click the hint bar at the bottom. [input-map.md](input-map.md) lists every action with its keys and its mouse target. The screen follows the terminal when you resize it.

Two states replace the tree: **Nothing needs review** when no file drifted (local overrides and user-only files are not drift), and **Scan failed** with the reason spelled out. Both still offer rescan and history.

## The diff screen

`Enter` on a file opens its diff. The layout follows the window width: five columns (hunk list, base, ours, theirs, result) from 200 columns, ours and theirs side by side with the result underneath from 100, and one stacked column below that. `v` cycles the layouts. Added, removed and changed lines are tinted across the whole row and marked in the gutter with `+`, `-` and `~`, in the colours of your Omarchy theme.

| Key | Action |
|---|---|
| `n` `p` | next, previous hunk |
| `N` `P` | next, previous conflict that is still unresolved |
| `o` `t` `b` `e` | for the selected hunk: mine, theirs, both, or edit in `$EDITOR` |
| `Tab` / `Shift+Tab` | move focus between panes |
| `[` `]` | narrow or widen the focused pane (a drag on the divider does the same) |
| `w` | write: opens the plan dialog |
| `Esc` | back to the tree |

The result pane updates as you choose. A conflict hunk with no choice blocks writing and the screen says so.

## Resolving a conflict

1. Find the file. Press `4` to filter to conflicts, or `/` and type part of the path.
2. Press `Enter`. Press `N` to jump to the first unresolved conflict. The selected hunk is highlighted in every pane.
3. Read ours and theirs next to the base. Choose with `o` (keep your side of this hunk), `t` (take upstream's), `b` (both, yours first) or `e` (edit by hand in `$EDITOR`; Trigmark hands the terminal over and takes it back).
4. Press `N` again for the next unresolved conflict and repeat until none is left.
5. Press `w`. The plan dialog lists the file, the action, where the backup will go and a diff summary. Focus starts on Cancel. Press `d` to expand the diff, `Tab` to move focus to Confirm and `Enter` (or `y`) to write.
6. Trigmark writes the file atomically, after copying the original into its backup store. If the file is under `~/.config/hypr` Trigmark then runs `hyprctl configerrors` and offers to undo if Hyprland reports errors.

A file with no conflicts can skip the hunks: from the tree press `m` and read the merge in the plan dialog, or press `t` to take upstream outright, or `o` to keep yours (which writes nothing and records the template as reviewed, so the file reads as an acknowledged local override). `d` on a file you chose to keep shows how the template differs from yours, so you can see what you are declining.

## Safety model

- Opening Trigmark, scanning, `status`, `diff`, `scan` and `history` never write configuration or state.
- Every change to a configuration file goes through a plan that lists each file, its action, its backup location and a diff summary. Nothing is written to those files until you confirm. Without a terminal, commands write nothing unless you pass `--yes`.
- Before a file is changed its original is copied into the backup store (`~/.local/state/trigmark/backups/<transaction>/`). A transaction records every file it touched with the hashes before and after, in `manifest.json`.
- Files are replaced atomically. Symlinks, files an app rewrites on its own, files without a template and files already equal to upstream are skipped with a reason.
- Every configuration transaction can be undone with `trigmark undo`, and an undo is a transaction that can be undone in turn. A file that changed after the transaction is left alone unless you name it with `--force`.
- `i` writes the ignored-path list immediately, without a plan. This state change is outside `trigmark undo`. To show an ignored file again, remove its path from the list and rescan as described under [the review screen](#the-review-screen).
- Some writes are outside the plan and outside `trigmark undo`: `trigmark snapshot --pre` copies the template roots into `/var/lib/trigmark/snapshots/` (pacman runs it before an upgrade, and nothing else is touched), `trigmark notify on` and `trigmark notify off` save the notice setting in Trigmark's state directory, the upgrade stamp the post-transaction hook leaves in `/var/lib/trigmark` (delete `/var/lib/trigmark/updated` to remove it), and `trigmark widget install`, `sync` and `remove`, which keep their own record, and make a backup directory `~/.config/omarchy/plugins/.io.github.moonbase2090.trigmark.bak.<time>/` when they replace an edited copy, and when `remove` deletes a copy that differs from what Trigmark installed, even with `--yes` (see the [bar widget](widget.md) page). Undo them by deleting the snapshot, running `notify` on or off again, or `widget remove`.
- Nothing is sent over the network. The only things Trigmark runs besides itself are `hyprctl configerrors` after a Hyprland write, `omarchy-notification-send` for the upgrade notice, `$EDITOR` when you ask to edit a hunk, and, for the widget commands, `omarchy-shell` to rescan plugins (all three), `omarchy plugin enable` and `omarchy bar put` (install only) and `omarchy plugin disable` (remove only).

## Recovering from backups

Trigmark keeps everything it needs to put a file back.

- **Undo a transaction.** `trigmark history` lists them, newest first. `trigmark undo` previews restoring the newest and asks; `trigmark undo <id>` picks another. See the [command reference](cli.md#history-and-undo). The same list is on the review screen under `H`.
- **A file changed since.** Undo names it and leaves it alone. `trigmark undo --force <path>` restores the backup over it.
- **By hand.** Each transaction is a plain directory: `~/.local/state/trigmark/backups/<transaction>/` holds the original files at their paths relative to your home (for example `.config/hypr/monitors.lua`) next to a `manifest.json` that names each action and its hashes. If Trigmark itself will not start, copy the file back with `cp`. Trigmark keeps the newest 100 transactions; the plan dialog lists any older ones it will prune with the write.
- **A configuration error after a Hyprland write.** Trigmark offers to undo straight away. If you decline, `trigmark undo --yes` does it later.
- **Base records.** Keep mine and take upstream record the template as the file's reviewed base; undo puts the previous base back, so an undone take upstream reads as upstream changed again.

## Uninstalling

1. Remove the hook Trigmark added to Omarchy: delete `~/.config/omarchy/hooks/post-update.d/trigmark`, and the `trigmark` row in `~/.config/omarchy/extensions/omarchy-menu.jsonc` (both were added by `trigmark integrate`, which showed you the change first).
2. Remove the bar widget: `trigmark widget remove` disables it and deletes your copy (do this before removing the binary).
3. Stop the upgrade notice: `systemctl --user disable --now trigmark-notify.path` if you enabled the packaged user unit.
4. Remove the program. With the package, `sudo pacman -Rns omarchy-trigmark` removes the binary, the pacman hooks, the user units and the packaged plugin copy. If you installed by hand, delete the binary and whatever you copied, including the two hooks in `/usr/share/libalpm/hooks/` (`10-trigmark-snapshot.hook`, `20-trigmark-updated.hook`) if you added them. Either way, `/var/lib/trigmark/` (the template snapshots and the upgrade stamp) belongs to neither the package nor your home, so removing the package leaves it behind: delete it yourself with `sudo rm -r /var/lib/trigmark`.
5. Optionally delete Trigmark's own data: `~/.local/state/trigmark` (backups, transaction records, notification setting) and `~/.local/share/trigmark` (recorded bases). Do this last: it is what undo reads, so after it Trigmark can no longer put files back.

None of this changes the template files Trigmark tracked; they stay exactly as they are now. Steps 1 and 2 do remove what Trigmark added under `~/.config`: the menu row, the update hook and the widget copy.
