#!/usr/bin/env bash
# Bam per-user Linux installer (self-extracting .run).
# Extracts the bundled browser (CEF + UI + Tor) into ~/.local/opt/bam and
# creates the launcher, desktop entry and icon. No root required.
set -euo pipefail

SILENT=0
UPDATE=0
RELAUNCH=0
UNINSTALL=0
WAIT_PID=""
DIR_OVERRIDE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --silent) SILENT=1 ;;
    --update) UPDATE=1 ;;
    --relaunch) RELAUNCH=1 ;;
    --uninstall) UNINSTALL=1 ;;
    --wait-pid)
      WAIT_PID="${2:-}"
      shift
      ;;
    --wait-pid=*) WAIT_PID="${1#*=}" ;;
    --dir)
      DIR_OVERRIDE="${2:-}"
      shift
      ;;
    --dir=*) DIR_OVERRIDE="${1#*=}" ;;
    -h|--help)
      cat <<'USAGE'
Bam installer (per-user, no root):
  BamSetup-<version>-linux-x86_64.run [--silent] [--dir <path>]
  BamSetup-<version>-linux-x86_64.run --uninstall [--dir <path>] [--purge]
Installs into ~/.local/opt/bam, creates ~/.local/bin/bam, a desktop entry
and the application icon. Your profile (~/.local/share/Bam) is kept on
uninstall unless --purge is passed.
USAGE
      exit 0
      ;;
    *) ;;
  esac
  shift
done

DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
DEFAULT_DIR="${HOME}/.local/opt/bam"
INSTALL_DIR="${DIR_OVERRIDE:-$DEFAULT_DIR}"
BIN_DIR="${HOME}/.local/bin"
DESKTOP_DIR="${DATA_HOME}/applications"
ICON_DIR="${DATA_HOME}/icons/hicolor/256x256/apps"

if [[ "${UNINSTALL}" == "1" ]]; then
  if [[ -x "${INSTALL_DIR}/uninstall.sh" ]]; then
    exec "${INSTALL_DIR}/uninstall.sh" "$@"
  fi
  rm -rf "${INSTALL_DIR}"
  rm -f "${BIN_DIR}/bam" "${DESKTOP_DIR}/bam.desktop" "${ICON_DIR}/bam.png"
  exit 0
fi

if [[ -n "${WAIT_PID}" ]]; then
  for _ in $(seq 1 200); do
    if ! kill -0 "${WAIT_PID}" 2>/dev/null; then
      break
    fi
    sleep 0.1
  done
fi

if [[ "${SILENT}" != "1" && "${UPDATE}" != "1" ]]; then
  echo "Bam will be installed to: ${INSTALL_DIR}"
  if [[ -t 0 ]]; then
    read -r -p "Continue? [Y/n] " answer
    case "${answer}" in
      n|N|no|NO) echo "Cancelled."; exit 1 ;;
    esac
  fi
fi

PAYLOAD_LINE="$(awk '{ sub(/\r$/, "") } /^__BAM_PAYLOAD_BELOW__$/{print NR + 1; exit 0}' "$0")"
if [[ -z "${PAYLOAD_LINE}" ]]; then
  echo "Installer payload is corrupted (marker missing)." >&2
  exit 1
fi
TMP="$(mktemp -d)"
trap 'rm -rf "${TMP}"' EXIT

tail -n +"${PAYLOAD_LINE}" "$0" | tar -xzf - -C "${TMP}"

if [[ "${UPDATE}" == "1" && -d "${INSTALL_DIR}" ]]; then
  find "${INSTALL_DIR}" -mindepth 1 -maxdepth 1 -exec rm -rf {} +
else
  mkdir -p "${INSTALL_DIR}"
fi
mkdir -p "${INSTALL_DIR}"
cp -a "${TMP}/." "${INSTALL_DIR}/"
chmod 755 "${INSTALL_DIR}/bam"
[[ -f "${INSTALL_DIR}/tor/tor" ]] && chmod 755 "${INSTALL_DIR}/tor/tor"
[[ -f "${INSTALL_DIR}/chrome-sandbox" ]] && chmod 4755 "${INSTALL_DIR}/chrome-sandbox" 2>/dev/null || true

mkdir -p "${BIN_DIR}" "${DESKTOP_DIR}" "${ICON_DIR}"
ln -sfn "${INSTALL_DIR}/bam" "${BIN_DIR}/bam"
if [[ -f "${INSTALL_DIR}/ui/bam-icon-256.png" ]]; then
  cp -f "${INSTALL_DIR}/ui/bam-icon-256.png" "${ICON_DIR}/bam.png"
fi

cat > "${DESKTOP_DIR}/bam.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Bam
Comment=a quiet browser
Exec="${INSTALL_DIR}/bam" %U
Icon=bam
Terminal=false
Categories=Network;WebBrowser;
MimeType=text/html;text/xml;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=Bam
StartupNotify=true
EOF

cat > "${INSTALL_DIR}/uninstall.sh" <<'UNINSTALL_EOF'
#!/usr/bin/env bash
set -euo pipefail
PURGE=0
for arg in "$@"; do
  [[ "$arg" == "--purge" ]] && PURGE=1
done
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rm -f "${HOME}/.local/bin/bam" "${DATA_HOME}/applications/bam.desktop" "${DATA_HOME}/icons/hicolor/256x256/apps/bam.png"
if [[ -x "${SELF_DIR}/tor/tor" ]]; then
  pkill -f "${SELF_DIR}/tor/tor" 2>/dev/null || true
fi
cd /
rm -rf "${SELF_DIR}"
if [[ "${PURGE}" == "1" ]]; then
  rm -rf "${DATA_HOME}/Bam" "${CONFIG_HOME}/Bam"
fi
echo "Bam uninstalled."
UNINSTALL_EOF
chmod 755 "${INSTALL_DIR}/uninstall.sh"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${DESKTOP_DIR}" >/dev/null 2>&1 || true
fi

if [[ "${SILENT}" != "1" ]]; then
  echo "Bam installed: ${INSTALL_DIR}/bam"
  echo "Launcher: ${BIN_DIR}/bam"
fi

if [[ "${RELAUNCH}" == "1" ]]; then
  ( setsid "${INSTALL_DIR}/bam" >/dev/null 2>&1 & )
fi
exit 0
__BAM_PAYLOAD_BELOW__
