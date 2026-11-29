#!/bin/bash
set -euo pipefail

repo=$(realpath "$1")
public_key=$(realpath "$2")
old_name=omarchy-drift-0.1.4-1-x86_64.pkg.tar.zst
previous=$(mktemp -d)
trap 'rm -rf -- "$previous"' EXIT
for asset in "$old_name" "$old_name.sig"; do
  if [[ -f /var/cache/pacman/pkg/$asset ]]; then
    cp "/var/cache/pacman/pkg/$asset" "$previous/"
  else
    curl --fail --location --silent --show-error \
      "https://github.com/moonbase2090/trigmark/releases/download/v0.1.4/$asset" -o "$previous/$asset"
  fi
done
docker run --rm -i -v "$repo:/new:ro" -v "$previous:/previous:ro" -v "$public_key:/production.asc:ro" \
  archlinux:base-devel bash -se <<'CONTAINER'
set -euo pipefail
pacman-key --init
pacman-key --populate archlinux
for key in /production.asc /new/trigmark-pacman-signing.pub.asc; do
  pacman-key --add "$key"
  fingerprint=$(gpg --show-keys --with-colons "$key" | awk -F: '$1=="fpr" {print $10;exit}')
  pacman-key --lsign-key "$fingerprint"
done
mkdir /old
cp /previous/* /old/
repo-add /old/omarchy-drift.db.tar.gz /old/*.pkg.tar.zst
cat >>/etc/pacman.conf <<'REPO'

[omarchy-drift]
SigLevel = Required DatabaseOptional
Server = file:///old
REPO
pacman -Syu --noconfirm omarchy-drift/omarchy-drift
test "$(pacman -Q omarchy-drift)" = "omarchy-drift 0.1.4-1"
mkdir -p /var/lib/drift/snapshots
echo 'previous snapshot' >/var/lib/drift/snapshots/retained
sed -i 's@file:///old@file:///new@' /etc/pacman.conf
pacman -Syyu --noconfirm
pacman -Q omarchy-trigmark
if pacman -Q omarchy-drift; then exit 1; fi
test "$(readlink /var/lib/drift)" = trigmark
test "$(cat /var/lib/trigmark/snapshots/retained)" = 'previous snapshot'
test "$(drift --version 2>/tmp/shim-note)" = "$(trigmark --version)"
grep -q 'renamed to trigmark' /tmp/shim-note
CONTAINER
