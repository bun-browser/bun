#!/usr/bin/env bash
# Packages target/bundle-linux into Linux distribution artifacts:
#   * BunSetup-<ver>-linux-x86_64.run  (per-user self-extracting installer)
#   * bun_<ver>_amd64.deb              (Debian/Ubuntu, if dpkg-deb is available)
#   * bun-<ver>-1.x86_64.rpm           (Fedora/RHEL, if rpmbuild is available)
#   * Bun-<ver>-x86_64.AppImage        (if appimagetool is installed)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUNDLE="${ROOT}/target/bundle-linux"
DIST="${ROOT}/dist/linux"
VERSION="$(awk -F'"' '/^version = /{print $2; exit}' "${ROOT}/Cargo.toml")"
if [[ -z "${VERSION}" ]]; then
  echo "cannot read version from Cargo.toml" >&2
  exit 1
fi
if [[ ! -x "${BUNDLE}/bun" ]]; then
  echo "bundle not found: ${BUNDLE}/bun (run scripts/build-linux.sh first)" >&2
  exit 1
fi
while read -r file; do
  [[ -s "$BUNDLE/$file" ]] || { echo "Missing or empty: $BUNDLE/$file" >&2; exit 1; }
done < "$ROOT/scripts/linux/cef-runtime.txt"
mkdir -p "${DIST}"
BUILD_TMP="$(mktemp -d)"
trap 'rm -rf "${BUILD_TMP}"' EXIT

ICON_SRC="${BUNDLE}/ui/bun-icon-256.png"

write_desktop() {
  local exec_path="$1" out="$2"
  cat > "${out}" <<EOF
[Desktop Entry]
Type=Application
Name=Bun
Comment=a quiet browser
Exec=${exec_path} %U
Icon=bun
Terminal=false
Categories=Network;WebBrowser;
MimeType=text/html;text/xml;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=Bun
StartupNotify=true
EOF
}

echo "packaging Bun ${VERSION}..."

# ── 1. Per-user self-extracting installer (.run) ─────────────────────────
RUN_NAME="BunSetup-${VERSION}-linux-x86_64.run"
RUN_PATH="${DIST}/${RUN_NAME}"
cat "${ROOT}/scripts/linux/installer.sh" > "${RUN_PATH}"
tar -czf - -C "${BUNDLE}" . >> "${RUN_PATH}"
chmod 755 "${RUN_PATH}"
echo "  created ${RUN_PATH} ($(du -h "${RUN_PATH}" | cut -f1))"

# ── 2. .deb (Debian / Ubuntu / Mint) ─────────────────────────────────────
if command -v dpkg-deb >/dev/null 2>&1; then
  DEB_ROOT="${BUILD_TMP}/deb"
  mkdir -p "${DEB_ROOT}/DEBIAN" "${DEB_ROOT}/opt/bun" "${DEB_ROOT}/usr/bin" \
    "${DEB_ROOT}/usr/share/applications" "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps"
  cp -a "${BUNDLE}/." "${DEB_ROOT}/opt/bun/"
  chmod 755 "${DEB_ROOT}/opt/bun/bun"
  [[ -f "${DEB_ROOT}/opt/bun/tor/tor" ]] && chmod 755 "${DEB_ROOT}/opt/bun/tor/tor"
  cat > "${DEB_ROOT}/usr/bin/bun" <<'EOF'
#!/bin/sh
exec /opt/bun/bun "$@"
EOF
  chmod 755 "${DEB_ROOT}/usr/bin/bun"
  write_desktop "/opt/bun/bun" "${DEB_ROOT}/usr/share/applications/bun.desktop"
  [[ -f "${ICON_SRC}" ]] && cp -f "${ICON_SRC}" "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps/bun.png"
  INSTALLED_KB="$(du -sk "${DEB_ROOT}/opt/bun" | cut -f1)"
  cat > "${DEB_ROOT}/DEBIAN/control" <<EOF
Package: bun
Version: ${VERSION}
Section: web
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Depends: libc6 (>= 2.31), libgtk-3-0 | libgtk-3-0t64, libnss3, libx11-6, libxcomposite1, libxdamage1, libxrandr2, libxkbcommon0, libgbm1, libxfixes3, libxext6, libxcb1, libxshmfence1, libasound2 | libasound2t64, libatk1.0-0 | libatk1.0-0t64, libatk-bridge2.0-0 | libatk-bridge2.0-0t64, libcups2 | libcups2t64, libpango-1.0-0, libcairo2, libdrm2, libexpat1
Maintainer: Bun <noreply@localhost>
Homepage: https://github.com/bun-browser/bun
Description: Bun - a quiet browser
 Bun is a minimal Chromium/CEF-based browser with a built-in ad/tracker
 shield, DNS-over-HTTPS, Tor mode and a built-in updater.
EOF
  DEB_PATH="${DIST}/bun_${VERSION}_amd64.deb"
  dpkg-deb --build --root-owner-group "${DEB_ROOT}" "${DEB_PATH}" >/dev/null
  echo "  created ${DEB_PATH} ($(du -h "${DEB_PATH}" | cut -f1))"
else
  echo "  .deb skipped (dpkg-deb not found; apt install dpkg-dev)"
fi

# ── 3. .rpm (Fedora / RHEL / openSUSE) ───────────────────────────────────
if command -v rpmbuild >/dev/null 2>&1; then
  RPM_TOP="${BUILD_TMP}/rpmbuild"
  mkdir -p "${RPM_TOP}/SOURCES" "${RPM_TOP}/SPECS"
  tar -czf "${RPM_TOP}/SOURCES/bundle.tar.gz" -C "${BUNDLE}" .
  cat > "${RPM_TOP}/SPECS/bun.spec" <<EOF
Name: bun
Version: ${VERSION}
Release: 1
Summary: Bun - a quiet browser
License: MIT OR Apache-2.0
BuildArch: x86_64
Source0: bundle.tar.gz

%description
Bun is a minimal Chromium/CEF-based browser with a built-in ad/tracker
shield, DNS-over-HTTPS, Tor mode and a built-in updater.

%install
mkdir -p %{buildroot}/opt/bun %{buildroot}/usr/bin %{buildroot}/usr/share/applications %{buildroot}/usr/share/icons/hicolor/256x256/apps
tar -xzf %{SOURCE0} -C %{buildroot}/opt/bun
chmod 755 %{buildroot}/opt/bun/bun
%{__cat} > %{buildroot}/usr/bin/bun <<'WRAP'
#!/bin/sh
exec /opt/bun/bun "\$@"
WRAP
chmod 755 %{buildroot}/usr/bin/bun
%{__cat} > %{buildroot}/usr/share/applications/bun.desktop <<'DESK'
[Desktop Entry]
Type=Application
Name=Bun
Comment=a quiet browser
Exec=/opt/bun/bun %U
Icon=bun
Terminal=false
Categories=Network;WebBrowser;
MimeType=text/html;text/xml;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=Bun
StartupNotify=true
DESK
%{__cp} -f %{buildroot}/opt/bun/ui/bun-icon-256.png %{buildroot}/usr/share/icons/hicolor/256x256/apps/bun.png

%files
/opt/bun
/usr/bin/bun
/usr/share/applications/bun.desktop
/usr/share/icons/hicolor/256x256/apps/bun.png

%changelog
EOF
  if rpmbuild -bb --define "_topdir ${RPM_TOP}" --define "debug_package %{nil}" \
      "${RPM_TOP}/SPECS/bun.spec" >/dev/null 2>&1; then
    RPM_BUILT="$(find "${RPM_TOP}/RPMS" -name '*.rpm' | head -n 1)"
    cp "${RPM_BUILT}" "${DIST}/bun-${VERSION}-1.x86_64.rpm"
    echo "  created ${DIST}/bun-${VERSION}-1.x86_64.rpm ($(du -h "${DIST}/bun-${VERSION}-1.x86_64.rpm" | cut -f1))"
  else
    echo "  .rpm build failed (rpmbuild error; try running rpmbuild manually)"
  fi
else
  echo "  .rpm skipped (rpmbuild not found; apt install rpm)"
fi

# ── 4. AppImage (universal single file) ──────────────────────────────────
APPIMAGETOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
if [[ -n "${APPIMAGETOOL}" && -x "${APPIMAGETOOL}" ]]; then
  APPDIR="${BUILD_TMP}/Bun.AppDir"
  mkdir -p "${APPDIR}/usr/lib/bun" "${APPDIR}/usr/share/applications" \
    "${APPDIR}/usr/share/icons/hicolor/256x256/apps"
  cp -a "${BUNDLE}/." "${APPDIR}/usr/lib/bun/"
  chmod 755 "${APPDIR}/usr/lib/bun/bun"
  [[ -f "${APPDIR}/usr/lib/bun/tor/tor" ]] && chmod 755 "${APPDIR}/usr/lib/bun/tor/tor"
  cat > "${APPDIR}/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "${HERE}/usr/lib/bun/bun" "$@"
EOF
  chmod 755 "${APPDIR}/AppRun"
  write_desktop "/usr/lib/bun/bun" "${APPDIR}/bun.desktop"
  cp -f "${APPDIR}/bun.desktop" "${APPDIR}/usr/share/applications/bun.desktop"
  if [[ -f "${ICON_SRC}" ]]; then
    cp -f "${ICON_SRC}" "${APPDIR}/bun.png"
    cp -f "${ICON_SRC}" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/bun.png"
  fi
  if ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "${APPIMAGETOOL}" "${APPDIR}" \
      "${DIST}/Bun-${VERSION}-x86_64.AppImage" >/dev/null 2>&1; then
    echo "  created ${DIST}/Bun-${VERSION}-x86_64.AppImage ($(du -h "${DIST}/Bun-${VERSION}-x86_64.AppImage" | cut -f1))"
  else
    echo "  AppImage build failed (appimagetool error)"
  fi
else
  echo "  AppImage skipped (appimagetool not found; set APPIMAGETOOL=/path/to/appimagetool)"
fi

echo "artifacts in ${DIST}:"
ls -lh "${DIST}" | tail -n +2 | awk '{print "  " $9 " (" $5 ")"}'
