#!/usr/bin/env bash
# Bam for Linux — one-line installer.
#
#   curl -fsSL https://raw.githubusercontent.com/bam-browser/bam/main/install.sh | bash
#
# Default mode installs the per-user self-extracting build (no root):
#   ~/.local/opt/bam, ~/.local/bin/bam, desktop entry and icon.
#
# Options:
#   --system            install a system package (.deb via apt, .rpm via dnf/zypper/yum)
#   --deb | --rpm       force a package type for --system
#   --appimage          install the AppImage to ~/.local/bin/Bam.AppImage
#   --version <x.y.z>   install a specific release instead of the latest
#   --dir <path>        install directory for the per-user build
#   --uninstall         remove the per-user installation (--purge also removes the profile)
#   --dry-run           print what would be downloaded/installed, change nothing
#   -h, --help          show this help
#
# Environment overrides (for mirrors/tests):
#   BAM_BASE_URL      release download base (default https://github.com/bam-browser/bam/releases)
#   BAM_FEED_URL      update feed base (default https://raw.githubusercontent.com/bam-browser/bam/updates)
#   BAM_MANIFEST_URL  direct URL of latest-linux.json
set -euo pipefail

REPO="${BAM_REPO:-bam-browser/bam}"
BASE_URL="${BAM_BASE_URL:-https://github.com/${REPO}/releases}"
FEED_URL="${BAM_FEED_URL:-https://raw.githubusercontent.com/${REPO}/updates}"
MANIFEST_URL="${BAM_MANIFEST_URL:-}"
DEFAULT_DIR="${HOME}/.local/opt/bam"

MODE="run"
FORCE_PKG=""
VERSION=""
INSTALL_DIR=""
DRY_RUN=0
PURGE=0

die() {
  echo "install.sh: $*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Bam for Linux installer

Usage:
  curl -fsSL https://raw.githubusercontent.com/bam-browser/bam/main/install.sh | bash
  curl -fsSL https://raw.githubusercontent.com/bam-browser/bam/main/install.sh | bash -s -- [options]

Options:
  --system            install a system package (.deb via apt, .rpm via dnf/zypper/yum)
  --deb | --rpm       force a package type for --system
  --appimage          install the AppImage to ~/.local/bin/Bam.AppImage
  --version <x.y.z>   install a specific release instead of the latest
  --dir <path>        install directory for the per-user build
  --uninstall         remove the per-user installation (--purge also removes the profile)
  --dry-run           print what would be downloaded/installed, change nothing
  -h, --help          show this help
EOF
}

have() { command -v "$1" >/dev/null 2>&1; }

fetch() {
  local url="$1" dest="$2"
  if have curl; then
    curl -fsSL --retry 3 --connect-timeout 20 -o "$dest" "$url"
  elif have wget; then
    wget -q --timeout=20 --tries=3 -O "$dest" "$url"
  else
    die "curl or wget is required"
  fi
}

sha256_of() {
  if have sha256sum; then
    sha256sum "$1" | awk '{print $1}'
  elif have shasum; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    die "sha256sum or shasum is required to verify downloads"
  fi
}

verify_sha256() {
  local file="$1" expected="$2"
  [[ "${expected}" =~ ^[0-9a-fA-F]{64}$ ]] || die "invalid SHA-256 for $(basename "${file}")"
  local actual
  actual="$(sha256_of "${file}" | tr 'A-F' 'a-f')"
  expected="$(printf '%s' "${expected}" | tr 'A-F' 'a-f')"
  if [[ "${actual}" != "${expected}" ]]; then
    die "SHA-256 mismatch for $(basename "${file}") (expected ${expected}, got ${actual})"
  fi
}

json_get() {
  # Reads a top-level string/number field from a flat JSON manifest.
  local file="$1" key="$2"
  local py=""
  if have python3 && python3 -c 'import json' >/dev/null 2>&1; then
    py="python3"
  elif have python && python -c 'import json' >/dev/null 2>&1; then
    py="python"
  fi
  if [[ -n "${py}" ]]; then
    "${py}" -c 'import json,sys
d=json.load(open(sys.argv[1],encoding="utf-8"))
v=d.get(sys.argv[2],"")
print("" if v is None else v)' "${file}" "${key}"
  else
    tr -d '\n\r' < "${file}" | sed -n 's/.*"'"${key}"'"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p'
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --system) MODE="system" ;;
    --deb) MODE="system"; FORCE_PKG="deb" ;;
    --rpm) MODE="system"; FORCE_PKG="rpm" ;;
    --appimage) MODE="appimage" ;;
    --version)
      VERSION="${2:-}"
      [[ -n "${VERSION}" ]] || die "--version requires a value"
      shift
      ;;
    --version=*) VERSION="${1#*=}" ;;
    --dir)
      INSTALL_DIR="${2:-}"
      [[ -n "${INSTALL_DIR}" ]] || die "--dir requires a value"
      shift
      ;;
    --dir=*) INSTALL_DIR="${1#*=}" ;;
    --uninstall) MODE="uninstall" ;;
    --purge) PURGE=1 ;;
    --dry-run) DRY_RUN=1 ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (try --help)" ;;
  esac
  shift
done

if [[ "${MODE}" == "uninstall" ]]; then
  target_dir="${INSTALL_DIR:-${DEFAULT_DIR}}"
  uninstaller="${target_dir}/uninstall.sh"
  if [[ ! -x "${uninstaller}" ]]; then
    die "Bam does not look installed in ${target_dir} (use --dir <path> if installed elsewhere)"
  fi
  args=()
  [[ "${PURGE}" == "1" ]] && args+=(--purge)
  if [[ "${DRY_RUN}" == "1" ]]; then
    echo "Would run: ${uninstaller} ${args[*]:-}"
    exit 0
  fi
  exec "${uninstaller}" "${args[@]}"
fi

OS_NAME="${BAM_TEST_OS:-$(uname -s)}"
ARCH_NAME="${BAM_TEST_ARCH:-$(uname -m)}"
[[ "${OS_NAME}" == "Linux" ]] || die "this installer is for Linux only"
[[ "${ARCH_NAME}" == "x86_64" ]] || die "only x86_64 is supported right now (detected ${ARCH_NAME})"

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP}"' EXIT

if [[ -n "${VERSION}" ]]; then
  VERSION="${VERSION#v}"
  TAG="v${VERSION}"
  FEED_VERSION_URL="${FEED_URL}/${TAG}"
else
  FEED_VERSION_URL=""
fi

MANIFEST="${MANIFEST_URL:-${FEED_VERSION_URL:-${FEED_URL}}/latest-linux.json}"
MANIFEST_FILE="${TMP}/latest-linux.json"
fetch "${MANIFEST}" "${MANIFEST_FILE}" || die "cannot download update manifest ${MANIFEST}"

LATEST_VERSION="$(json_get "${MANIFEST_FILE}" version)"
RUN_URL="$(json_get "${MANIFEST_FILE}" url)"
RUN_SHA="$(json_get "${MANIFEST_FILE}" sha256)"
[[ -n "${LATEST_VERSION}" ]] || die "malformed update manifest (missing version)"
[[ -n "${RUN_URL}" ]] || die "malformed update manifest (missing url)"
ASSET_BASE="${BASE_URL}/download/v${LATEST_VERSION}"
ASSET_FEED_URL="${FEED_VERSION_URL:-${FEED_URL}/v${LATEST_VERSION}}"

# Optional SHA256SUMS lookup for .deb/.rpm/AppImage assets.
asset_sha() {
  local filename="$1"
  if [[ ! -f "${TMP}/SHA256SUMS" ]]; then
    fetch "${ASSET_FEED_URL}/SHA256SUMS" "${TMP}/SHA256SUMS" 2>/dev/null || return 1
  fi
  awk -v f="${filename}" '$2==f || $2=="*"f {print $1}' "${TMP}/SHA256SUMS" | head -n 1
}

if [[ "${MODE}" == "run" ]]; then
  filename="BamSetup-${LATEST_VERSION}-linux-x86_64.run"
  dest="${TMP}/${filename}"
  target_dir="${INSTALL_DIR:-${DEFAULT_DIR}}"
  if [[ "${DRY_RUN}" == "1" ]]; then
    echo "Bam ${LATEST_VERSION} (per-user install)"
    echo "  manifest: ${MANIFEST}"
    echo "  download: ${RUN_URL}"
    echo "  verify:   sha256 ${RUN_SHA}"
    echo "  install:  ${filename} --silent --dir ${target_dir}"
    exit 0
  fi
  echo "Downloading Bam ${LATEST_VERSION}..."
  fetch "${RUN_URL}" "${dest}"
  verify_sha256 "${dest}" "${RUN_SHA}"
  args=(--silent)
  [[ -n "${INSTALL_DIR}" ]] && args+=(--dir "${INSTALL_DIR}")
  bash "${dest}" "${args[@]}"
  echo "Bam ${LATEST_VERSION} installed to ${target_dir}."
  case ":${PATH}:" in
    *":${HOME}/.local/bin:"*) ;;
    *)
      echo "Note: ~/.local/bin is not in your PATH."
      echo "      Add this to your shell profile:  export PATH=\"\$HOME/.local/bin:\$PATH\""
      ;;
  esac
  echo "Run: bam"
  exit 0
fi

if [[ "${MODE}" == "system" ]]; then
  pkg="${FORCE_PKG}"
  if [[ -z "${pkg}" ]]; then
    if have apt-get || have apt; then
      pkg="deb"
    elif have dnf || have zypper || have yum; then
      pkg="rpm"
    else
      die "unsupported package manager (supported: apt, dnf, yum, zypper); use the default per-user install instead"
    fi
  fi
  filename=""
  case "${pkg}" in
    deb) filename="bam_${LATEST_VERSION}_amd64.deb" ;;
    rpm) filename="bam-${LATEST_VERSION}-1.x86_64.rpm" ;;
    *) die "unknown package type: ${pkg}" ;;
  esac
  url="${ASSET_BASE}/${filename}"
  sha="$(asset_sha "${filename}" || true)"
  [[ -n "${sha}" ]] || die "no checksum for ${filename} in the update feed"
  dest="${TMP}/${filename}"
  if [[ "${DRY_RUN}" == "1" ]]; then
    echo "Bam ${LATEST_VERSION} (system package ${pkg})"
    echo "  download: ${url}"
    echo "  verify:   sha256 ${sha}"
    exit 0
  fi
  echo "Downloading ${filename}..."
  fetch "${url}" "${dest}"
  verify_sha256 "${dest}" "${sha}"
  sudo_cmd=""
  if [[ "${EUID}" -ne 0 ]]; then
    have sudo || die "sudo is required to install a system package"
    sudo_cmd="sudo"
  fi
  if [[ "${pkg}" == "deb" ]]; then
    ${sudo_cmd} apt-get install -y "${dest}" || ${sudo_cmd} apt install -y "${dest}"
  elif have dnf; then
    ${sudo_cmd} dnf install -y "${dest}"
  elif have zypper; then
    ${sudo_cmd} zypper --non-interactive install "${dest}"
  else
    ${sudo_cmd} yum install -y "${dest}"
  fi
  echo "Bam ${LATEST_VERSION} installed."
  exit 0
fi

if [[ "${MODE}" == "appimage" ]]; then
  filename="Bam-${LATEST_VERSION}-x86_64.AppImage"
  url="${ASSET_BASE}/${filename}"
  sha="$(asset_sha "${filename}" || true)"
  [[ -n "${sha}" ]] || die "no AppImage checksum for ${filename} in the update feed"
  bin_dir="${INSTALL_DIR:-${HOME}/.local/bin}"
  appimage="${bin_dir}/Bam.AppImage"
  if [[ "${DRY_RUN}" == "1" ]]; then
    echo "Bam ${LATEST_VERSION} (AppImage)"
    echo "  download: ${url}"
    echo "  verify:   sha256 ${sha}"
    echo "  install:  ${appimage} (+ symlink ${bin_dir}/bam)"
    exit 0
  fi
  mkdir -p "${bin_dir}"
  echo "Downloading ${filename}..."
  tmp_file="${TMP}/${filename}"
  fetch "${url}" "${tmp_file}"
  verify_sha256 "${tmp_file}" "${sha}"
  mv -f "${tmp_file}" "${appimage}"
  chmod 755 "${appimage}"
  ln -sfn "${appimage}" "${bin_dir}/bam"
  echo "Bam ${LATEST_VERSION} AppImage installed to ${appimage}."
  echo "Run: ${bin_dir}/bam"
  exit 0
fi
