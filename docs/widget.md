# Bar widget

The widget in `plugin/` has the id `io.github.moonbase2090.trigmark`. It runs `trigmark status --bar` every five minutes and shows the drifted count in the Omarchy bar. The pill hides when nothing has drifted, its tooltip names the count, and a click opens Trigmark in the floating window (`omarchy-launch-or-focus-tui --app-id=TUI.float trigmark`), or focuses it if it is already open.

To use it:

```sh
trigmark widget install --dry-run
trigmark widget install
```

`install` and `sync` use the packaged widget in `/usr/share/omarchy-trigmark/plugin` by default. To use the widget from a checkout, pass `--source ./plugin` or set `TRIGMARK_PLUGIN_DIR=./plugin`. An explicit `--source` takes precedence.

`install` copies the widget to `~/.config/omarchy/plugins/io.github.moonbase2090.trigmark`, rescans the plugins, enables the widget and puts it on the bar. `--dry-run` shows the files and the commands first, and `--no-place` skips the bar. After a package upgrade `trigmark widget sync` refreshes the copy; if you edited it, Trigmark asks (`--force` to replace it, with a backup) instead of overwriting. `trigmark widget remove` disables the widget and deletes your copy; if the copy differs from what Trigmark installed, it first saves a `.io.github.moonbase2090.trigmark.bak.<time>/` backup, even with `--yes`. All of this is in the [command reference](cli.md#bar-widget).

If `trigmark` is missing, the widget says "Trigmark missing" with a pointer to the install steps; if its version does not match the widget it says "Trigmark mismatch" and what to update; if `trigmark status --bar` fails it says "Trigmark error". It never installs anything.

Doing it by hand works too: copy the folder, then run `omarchy plugin validate` on it and put it on the bar.

```text
omarchy plugin validate ./plugin
omarchy bar put io.github.moonbase2090.trigmark
```

The chip adds ` drifted` to the JSON count. For example, `"text":"3"` displays as `3 drifted`, and `"text":""` hides the chip. To inspect the JSON, run

```sh
trigmark status --bar
```

## Restore an archived Drift widget

During migration, `trigmark widget sync` prints the location of the archived `drift.status` folder. To restore a previously visible widget, move that folder back to `drift.status` in your plugins directory, then run

```text
omarchy-shell shell rescanPlugins
omarchy plugin enable drift.status --before io.github.moonbase2090.trigmark
omarchy plugin disable io.github.moonbase2090.trigmark
```

If the old widget was disabled, restoring its folder and rescanning the plugins restores that state.
