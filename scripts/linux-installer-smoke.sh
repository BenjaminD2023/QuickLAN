#!/usr/bin/env bash
# Isolated Ubuntu runner. Exercise the installed desktop, Secret Service and
# the same polkit launcher used by Connect. Interactive user prompts still
# require a physical desktop session.
set -euo pipefail
[[ ${CI:-} == true && $# == 1 && -f $1 ]]
package=$(dpkg-deb --field "$1" Package)
version=$(dpkg-deb --field "$1" Version)
[[ $version == "$(node -p "require('./package.json').version")" ]]
sudo apt-get install -y "$(realpath "$1")"
helper=$(dpkg -L "$package" | awk '/\/resources\/engine\/quicklan-engine$/')
[[ -f $helper && -x $helper ]]
cmp "$helper" src-tauri/resources/engine/quicklan-engine
sudo --preserve-env=CI target/debug/examples/engine_smoke "$helper" --installed
# Create a disposable login keyring under the test user's home and confirm
# Secret Service can persist a network credential and remove it again.
dbus-run-session -- bash -eu -c '
  export XDG_DATA_HOME="$RUNNER_TEMP/quicklan-keyring/data"
  mkdir -p "$XDG_DATA_HOME"
  printf %s "disposable-ci-keyring" | gnome-keyring-daemon --unlock
  gnome-keyring-daemon --start --components=secrets
  cargo test -p quicklan-core --features os-vault --locked native_credential_round_trip -- --ignored
'
# Launch as the runner user and require a mapped QuickLAN window. Keep root
# privileges confined to the helper test and Debian package operations.
xvfb-run -a dbus-run-session -- bash -eu -c '
  /usr/bin/quicklan &
  window_pid=$!
  trap '\''kill "$window_pid" 2>/dev/null || true'\'' EXIT
  timeout 25s xdotool search --sync --onlyvisible --name "^QuickLAN$" >/dev/null
'
sudo apt-get remove -y "$package"
[[ ! -e $helper ]]
