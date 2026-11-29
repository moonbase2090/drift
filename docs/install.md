# Install

The package is named `omarchy-trigmark` and provides the `trigmark` command. It targets Omarchy on x86_64 Arch Linux.

## Signed pacman repository

These steps work after the first signed release has been published. Download the public key:

```bash
curl -fLO https://raw.githubusercontent.com/moonbase2090/trigmark/main/keys/trigmark-pacman-signing.pub.asc
gpg --show-keys --with-fingerprint trigmark-pacman-signing.pub.asc
```

Check the full fingerprint against the published value:

```text
F636 5E85 6F3A 896B ABDA A4BD 3787 05A4 14BF 786C
```

The Ed25519 signing key expires on 2028-11-12. Import and locally trust that key:

```bash
sudo pacman-key --add trigmark-pacman-signing.pub.asc
sudo pacman-key --lsign-key F6365E856F3A896BABDAA4BD378705A414BF786C
```

Add this block to `/etc/pacman.conf`:

```ini
[omarchy-trigmark]
SigLevel = Required DatabaseRequired
Server = https://github.com/moonbase2090/trigmark/releases/download/pacman-repo
```

Both the repository database and package require signatures. Install with a full system upgrade:

```bash
sudo pacman -Syu omarchy-trigmark
trigmark --version
systemctl --user enable --now trigmark-notify.path
trigmark widget install
```

`trigmark widget install` previews the plugin installation and asks before writing. If the package conflicts with another provider of `trigmark`, review pacman's proposed replacement before accepting. Run `trigmark widget sync` after upgrading to refresh the installed bar widget.

To uninstall, remove the widget before the binary (`trigmark widget remove`), disable the notice (`systemctl --user disable --now trigmark-notify.path`), then remove the package with `sudo pacman -R omarchy-trigmark`. Runtime snapshots under `/var/lib/trigmark` and user backups remain. See the [history and undo instructions](../README.md#history-and-undo) before deleting them.

## AUR

AUR publishing is planned for later, when registration reopens. The package name will remain `omarchy-trigmark`. No AUR account or SSH key is needed for the signed repository above.
