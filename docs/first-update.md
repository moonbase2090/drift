# The first-update scenario

On a fresh install Trigmark has no previous copy of the templates, so it cannot tell a change of yours from a change of upstream's. [`scripts/first-update.sh`](../scripts/first-update.sh) plays the first upgrade end to end in a scratch root and checks that Trigmark ends up with an exact base for every file, says so, and tells you.

`cargo test` runs it (`crates/trigmark-cli/tests/first_update.rs`); you can run it by hand:

```bash
cargo build -p trigmark-cli
TRIGMARK_BIN=target/debug/trigmark scripts/first-update.sh
```

The scratch root stands in for `/` through `TRIGMARK_ROOT`, so the script never touches your configuration, your pacman database or your home. It builds an `omarchy-settings` package database with templates and an `mtree`, a home with five tracked files (two untouched, three edited by the user), no package cache, no snapshots and no recorded bases. Then:

1. **Fresh install.** `trigmark scan` shows every file with `(base: none)` and the edited ones as `local override [base unknown]`.
2. **Control.** The same package upgrade without Trigmark's hooks leaves every file at `(base: none)`: an untouched file that upstream changed reads as a local override, which is the confusion the hooks exist to prevent.
3. **Upgrade with the hooks.** The scenario runs the `Exec` line of `packaging/10-trigmark-snapshot.hook` before the package changes (it copies the template roots to `/var/lib/trigmark/snapshots/4.5.0-2`), swaps the package, writes the upgrade into `pacman.log` as pacman does, then runs the `PostTransaction` hook (the upgrade stamp) and the notice helper the user unit starts.
4. **Exact bases.** `trigmark scan` now reads `(base: snapshot)` for every file that differs from its template, with the right states: one clean merge, one conflict, one plain upstream change, one local override. `trigmark diff` and `trigmark diff --json` name the snapshot as the base source (`base_provenance`).
5. **Notification.** The fake `omarchy-notification-send` received `3 configs drifted`, normal urgency, with the click action that opens Trigmark. The control system received nothing.
6. **Keeping a file** records its template as a reviewed base, and the file then reads `(base: reviewed)`.

The same base source is shown per file in the review screen's summary pane (`base: snapshot`).
