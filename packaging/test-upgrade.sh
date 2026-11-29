#!/bin/bash
set -euo pipefail

if [[ ${1:-} == --inside-disposable-container ]]; then
  [[ -f /.dockerenv && $EUID == 0 ]] || exit 2
  new=$(realpath "$2")
  previous=$(realpath "$3")
  production=$(realpath "$4")
  pacman-key --init
  pacman-key --populate archlinux
  for key in "$production" "$new/trigmark-pacman-signing.pub.asc"; do
    pacman-key --add "$key"
    fingerprint=$(gpg --show-keys --with-colons "$key" | awk -F: '$1=="fpr" {print $10;exit}')
    pacman-key --lsign-key "$fingerprint"
  done
  old=$(mktemp -d /var/tmp/trigmark-old-repo.XXXXXXXX)
  chmod 755 "$old"
  cp "$previous"/* "$old/"
  repo-add "$old/omarchy-drift.db.tar.gz" "$old"/*.pkg.tar.zst
  cat >>/etc/pacman.conf <<REPO

[omarchy-drift]
SigLevel = Required DatabaseOptional
Server = file://$old
REPO
  pacman -Syu --noconfirm omarchy-drift/omarchy-drift
  test "$(pacman -Q omarchy-drift)" = "omarchy-drift 0.1.4-1"
  mkdir -p /var/lib/drift/snapshots
  echo 'previous snapshot' >/var/lib/drift/snapshots/retained
  sed -i "s@file://$old@file://$new@" /etc/pacman.conf
  pacman -Syyu --noconfirm
  pacman -Q omarchy-trigmark
  if pacman -Qq | grep -Fx omarchy-drift; then exit 1; fi
  test "$(readlink /var/lib/drift)" = trigmark
  test "$(cat /var/lib/trigmark/snapshots/retained)" = 'previous snapshot'
  test "$(drift --version 2>/tmp/shim-note)" = "$(trigmark --version)"
  grep -q 'renamed to trigmark' /tmp/shim-note
  exit 0
fi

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
if [[ ${TRIGMARK_TEST_DISPOSABLE_ARCH:-} == 1 ]]; then
  "$0" --inside-disposable-container "$repo" "$previous" "$public_key"
else
  docker run --rm -v "$(realpath "$0"):/test-upgrade:ro" -v "$repo:/new:ro" \
    -v "$previous:/previous:ro" -v "$public_key:/production.asc:ro" \
    archlinux:base-devel bash /test-upgrade --inside-disposable-container /new /previous /production.asc
fi
