#!/usr/bin/env bash
# Packages target/bundle-linux into Linux distribution artifacts:
#   * BamSetup-<ver>-linux-x86_64.run  (per-user self-extracting installer)
#   * bam_<ver>_amd64.deb              (Debian/Ubuntu, if dpkg-deb is available)
#   * bam-<ver>-1.x86_64.rpm           (Fedora/RHEL, if rpmbuild is available)
#   * Bam-<ver>-x86_64.AppImage        (if appimagetool is installed)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUNDLE="${ROOT}/target/bundle-linux"
DIST="${ROOT}/dist/linux"
VERSION="$(awk -F'"' '/^version = /{print $2; exit}' "${ROOT}/Cargo.toml")"
if [[ -z "${VERSION}" ]]; then
  echo "cannot read version from Cargo.toml" >&2
  exit 1
fi
if [[ ! -x "${BUNDLE}/bam" ]]; then
  echo "bundle not found: ${BUNDLE}/bam (run scripts/build-linux.sh first)" >&2
  exit 1
fi
mkdir -p "${DIST}"
BUILD_TMP="$(mktemp -d)"
trap 'rm -rf "${BUILD_TMP}"' EXIT

ICON_SRC="${BUNDLE}/ui/bam-icon-256.png"

write_desktop() {
  local exec_path="$1" out="$2"
  cat > "${out}" <<EOF
[Desktop Entry]
Type=Application
Name=Bam
Comment=a quiet browser
Exec=${exec_path} %U
Icon=bam
Terminal=false
Categories=Network;WebBrowser;
MimeType=text/html;text/xml;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=Bam
StartupNotify=true
EOF
}

echo "packaging Bam ${VERSION}..."

# ── 1. Per-user self-extracting installer (.run) ─────────────────────────
RUN_NAME="BamSetup-${VERSION}-linux-x86_64.run"
RUN_PATH="${DIST}/${RUN_NAME}"
cat "${ROOT}/scripts/linux/installer.sh" > "${RUN_PATH}"
tar -czf - -C "${BUNDLE}" . >> "${RUN_PATH}"
chmod 755 "${RUN_PATH}"
echo "  created ${RUN_PATH} ($(du -h "${RUN_PATH}" | cut -f1))"

# ── 2. .deb (Debian / Ubuntu / Mint) ─────────────────────────────────────
if command -v dpkg-deb >/dev/null 2>&1; then
  DEB_ROOT="${BUILD_TMP}/deb"
  mkdir -p "${DEB_ROOT}/DEBIAN" "${DEB_ROOT}/opt/bam" "${DEB_ROOT}/usr/bin" \
    "${DEB_ROOT}/usr/share/applications" "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps"
  cp -a "${BUNDLE}/." "${DEB_ROOT}/opt/bam/"
  chmod 755 "${DEB_ROOT}/opt/bam/bam"
  [[ -f "${DEB_ROOT}/opt/bam/tor/tor" ]] && chmod 755 "${DEB_ROOT}/opt/bam/tor/tor"
  cat > "${DEB_ROOT}/usr/bin/bam" <<'EOF'
#!/bin/sh
exec /opt/bam/bam "$@"
EOF
  chmod 755 "${DEB_ROOT}/usr/bin/bam"
  write_desktop "/opt/bam/bam" "${DEB_ROOT}/usr/share/applications/bam.desktop"
  [[ -f "${ICON_SRC}" ]] && cp -f "${ICON_SRC}" "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps/bam.png"
  INSTALLED_KB="$(du -sk "${DEB_ROOT}/opt/bam" | cut -f1)"
  cat > "${DEB_ROOT}/DEBIAN/control" <<EOF
Package: bam
Version: ${VERSION}
Section: web
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Depends: libc6 (>= 2.31), libgtk-3-0 | libgtk-3-0t64, libnss3, libx11-6, libxcomposite1, libxdamage1, libxrandr2, libxkbcommon0, libgbm1, libxfixes3, libxext6, libxcb1, libxshmfence1, libasound2 | libasound2t64, libatk1.0-0 | libatk1.0-0t64, libatk-bridge2.0-0 | libatk-bridge2.0-0t64, libcups2 | libcups2t64, libpango-1.0-0, libcairo2, libdrm2, libexpat1
Maintainer: Bam <noreply@localhost>
Homepage: https://github.com/bam-browser/bam
Description: Bam - a quiet browser
 Bam is a minimal Chromium/CEF-based browser with a built-in ad/tracker
 shield, DNS-over-HTTPS, Tor mode and a built-in updater.
EOF
  DEB_PATH="${DIST}/bam_${VERSION}_amd64.deb"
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
  cat > "${RPM_TOP}/SPECS/bam.spec" <<EOF
Name: bam
Version: ${VERSION}
Release: 1
Summary: Bam - a quiet browser
License: MIT OR Apache-2.0
BuildArch: x86_64
Source0: bundle.tar.gz

%description
Bam is a minimal Chromium/CEF-based browser with a built-in ad/tracker
shield, DNS-over-HTTPS, Tor mode and a built-in updater.

%install
mkdir -p %{buildroot}/opt/bam %{buildroot}/usr/bin %{buildroot}/usr/share/applications %{buildroot}/usr/share/icons/hicolor/256x256/apps
tar -xzf %{SOURCE0} -C %{buildroot}/opt/bam
chmod 755 %{buildroot}/opt/bam/bam
%{__cat} > %{buildroot}/usr/bin/bam <<'WRAP'
#!/bin/sh
exec /opt/bam/bam "\$@"
WRAP
chmod 755 %{buildroot}/usr/bin/bam
%{__cat} > %{buildroot}/usr/share/applications/bam.desktop <<'DESK'
[Desktop Entry]
Type=Application
Name=Bam
Comment=a quiet browser
Exec=/opt/bam/bam %U
Icon=bam
Terminal=false
Categories=Network;WebBrowser;
MimeType=text/html;text/xml;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=Bam
StartupNotify=true
DESK
%{__cp} -f %{buildroot}/opt/bam/ui/bam-icon-256.png %{buildroot}/usr/share/icons/hicolor/256x256/apps/bam.png

%files
/opt/bam
/usr/bin/bam
/usr/share/applications/bam.desktop
/usr/share/icons/hicolor/256x256/apps/bam.png

%changelog
EOF
  if rpmbuild -bb --define "_topdir ${RPM_TOP}" --define "debug_package %{nil}" \
      "${RPM_TOP}/SPECS/bam.spec" >/dev/null 2>&1; then
    RPM_BUILT="$(find "${RPM_TOP}/RPMS" -name '*.rpm' | head -n 1)"
    cp "${RPM_BUILT}" "${DIST}/bam-${VERSION}-1.x86_64.rpm"
    echo "  created ${DIST}/bam-${VERSION}-1.x86_64.rpm ($(du -h "${DIST}/bam-${VERSION}-1.x86_64.rpm" | cut -f1))"
  else
    echo "  .rpm build failed (rpmbuild error; try running rpmbuild manually)"
  fi
else
  echo "  .rpm skipped (rpmbuild not found; apt install rpm)"
fi

# ── 4. AppImage (universal single file) ──────────────────────────────────
APPIMAGETOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
if [[ -n "${APPIMAGETOOL}" && -x "${APPIMAGETOOL}" ]]; then
  APPDIR="${BUILD_TMP}/Bam.AppDir"
  mkdir -p "${APPDIR}/usr/lib/bam" "${APPDIR}/usr/share/applications" \
    "${APPDIR}/usr/share/icons/hicolor/256x256/apps"
  cp -a "${BUNDLE}/." "${APPDIR}/usr/lib/bam/"
  chmod 755 "${APPDIR}/usr/lib/bam/bam"
  [[ -f "${APPDIR}/usr/lib/bam/tor/tor" ]] && chmod 755 "${APPDIR}/usr/lib/bam/tor/tor"
  cat > "${APPDIR}/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "${HERE}/usr/lib/bam/bam" "$@"
EOF
  chmod 755 "${APPDIR}/AppRun"
  write_desktop "/usr/lib/bam/bam" "${APPDIR}/bam.desktop"
  cp -f "${APPDIR}/bam.desktop" "${APPDIR}/usr/share/applications/bam.desktop"
  if [[ -f "${ICON_SRC}" ]]; then
    cp -f "${ICON_SRC}" "${APPDIR}/bam.png"
    cp -f "${ICON_SRC}" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/bam.png"
  fi
  if ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "${APPIMAGETOOL}" "${APPDIR}" \
      "${DIST}/Bam-${VERSION}-x86_64.AppImage" >/dev/null 2>&1; then
    echo "  created ${DIST}/Bam-${VERSION}-x86_64.AppImage ($(du -h "${DIST}/Bam-${VERSION}-x86_64.AppImage" | cut -f1))"
  else
    echo "  AppImage build failed (appimagetool error)"
  fi
else
  echo "  AppImage skipped (appimagetool not found; set APPIMAGETOOL=/path/to/appimagetool)"
fi

echo "artifacts in ${DIST}:"
ls -lh "${DIST}" | tail -n +2 | awk '{print "  " $9 " (" $5 ")"}'
