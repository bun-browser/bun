#!/usr/bin/env bash
# Check the final release artifacts outside the build tree.
set -euo pipefail
version="${1:?expected release version}"
here="$(cd "$(dirname "$0")" && pwd)"
manifest="$here/cef-runtime.txt"
dist="$here/../../dist/linux"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
export HOME="$tmp/home"
export TMPDIR="$tmp" XDG_SESSION_TYPE=x11
unset LOCALAPPDATA XDG_DATA_HOME XDG_CONFIG_HOME XDG_CACHE_HOME WAYLAND_DISPLAY

check_bundle() {
  local dir="$1" libs
  echo "Checking $dir"
  while read -r file; do
    [[ -s "$dir/$file" ]] || { echo "Missing or empty: $dir/$file" >&2; exit 1; }
  done < "$manifest"
  libs="$(env -u LD_LIBRARY_PATH ldd "$dir/bun")"
  if [[ "$libs" == *"not found"* || "$libs" != *"libcef.so => $dir/libcef.so ("* ]]; then
    echo "$libs" >&2
    exit 1
  fi
}

bash "$dist/BunSetup-$version-linux-x86_64.run" --silent
check_bundle "$HOME/.local/opt/bun"
dpkg-deb -x "$dist/bun_${version}_amd64.deb" deb
check_bundle "$tmp/deb/opt/bun"
mkdir rpm
rpm2cpio "$dist/bun-$version-1.x86_64.rpm" | (cd rpm && cpio -idm --quiet)
check_bundle "$tmp/rpm/opt/bun"
"$dist/Bun-$version-x86_64.AppImage" --appimage-extract >/dev/null
check_bundle "$tmp/squashfs-root/usr/lib/bun"

# A live process alone can be stuck during CEF initialization.
xvfb-run -a bash -eu <<'SMOKE'
  env -u LD_LIBRARY_PATH "$HOME/.local/bin/bun" about:blank &
  pid=$!
  trap "kill $pid 2>/dev/null || true; wait $pid || true" EXIT
  timeout 30 xdotool search --sync --onlyvisible --class "^Bun$"
  kill -0 "$pid"
SMOKE
