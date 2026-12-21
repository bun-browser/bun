#!/usr/bin/env bash
# Generates release manifests for the in-browser updater and install.sh:
#   <dist>/latest-linux.json   (always, from BamSetup-<ver>-linux-x86_64.run)
#   <dist>/latest-windows.json (when BamSetup-<ver>.exe is present)
#   <dist>/SHA256SUMS          (checksums of all release assets)
#
# These files are internal: the release workflow publishes them to the
# `updates` branch (raw.githubusercontent.com/<repo>/updates/...), not as
# assets on the public GitHub Release page.
#
# Usage:
#   scripts/gen-manifests.sh [dist-dir] [version] [notes-file] [repo]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST="${1:-${ROOT}/dist/release}"
VERSION="${2:-$(awk -F'"' '/^version = /{print $2; exit}' "${ROOT}/Cargo.toml")}"
NOTES_FILE="${3:-}"
REPO="${4:-bam-browser/bam}"
# Base URL used for asset download links inside the manifests.
RELEASE_BASE="${RELEASE_BASE:-https://github.com/${REPO}/releases}"

VERSION="${VERSION#v}"
if [[ -z "${VERSION}" ]]; then
  echo "gen-manifests: version is empty" >&2
  exit 1
fi
TAG="v${VERSION}"
if [[ ! -d "${DIST}" ]]; then
  echo "gen-manifests: ${DIST} does not exist" >&2
  exit 1
fi

PYTHON_BIN=""
if command -v python3 >/dev/null 2>&1 && python3 -c 'import json' >/dev/null 2>&1; then
  PYTHON_BIN="python3"
elif command -v python >/dev/null 2>&1 && python -c 'import json' >/dev/null 2>&1; then
  PYTHON_BIN="python"
fi

sha256_of() {
  sha256sum "$1" | awk '{print $1}'
}

write_manifest() {
  local file="$1" asset="$2" out="$3"
  local url="${RELEASE_BASE}/download/${TAG}/${asset}"
  local sha size
  sha="$(sha256_of "${file}")"
  size="$(wc -c < "${file}" | tr -d ' ')"
  if [[ -n "${PYTHON_BIN}" ]]; then
    "${PYTHON_BIN}" - "${VERSION}" "${url}" "${sha}" "${size}" "${NOTES_FILE}" "${out}" <<'PY'
import json, os, sys
version, url, sha, size, notes_file, out = sys.argv[1:7]
notes = ""
if notes_file and os.path.isfile(notes_file):
    with open(notes_file, encoding="utf-8") as f:
        notes = f.read().strip()
data = {"version": version, "url": url, "sha256": sha, "size": int(size), "notes": notes}
with open(out, "w", encoding="utf-8") as f:
    json.dump(data, f, ensure_ascii=False, indent=2)
    f.write("\n")
PY
  else
    # Minimal fallback without python3 (notes must not contain quotes/newlines).
    local notes=""
    if [[ -n "${NOTES_FILE}" && -f "${NOTES_FILE}" ]]; then
      notes="$(tr -d '\r' < "${NOTES_FILE}" | tr '\n' ' ' | sed 's/"/\\"/g')"
    fi
    cat > "${out}" <<EOF
{
  "version": "${VERSION}",
  "url": "${url}",
  "sha256": "${sha}",
  "size": ${size},
  "notes": "${notes}"
}
EOF
  fi
  echo "  created ${out}"
}

RUN_NAME="BamSetup-${VERSION}-linux-x86_64.run"
if [[ -f "${DIST}/${RUN_NAME}" ]]; then
  write_manifest "${DIST}/${RUN_NAME}" "${RUN_NAME}" "${DIST}/latest-linux.json"
else
  echo "  warning: ${DIST}/${RUN_NAME} not found, skipping latest-linux.json" >&2
fi

WIN_NAME="BamSetup-${VERSION}.exe"
if [[ -f "${DIST}/${WIN_NAME}" ]]; then
  write_manifest "${DIST}/${WIN_NAME}" "${WIN_NAME}" "${DIST}/latest-windows.json"
elif [[ -f "${DIST}/latest-windows.json" ]]; then
  echo "  keeping existing ${DIST}/latest-windows.json"
else
  echo "  note: ${DIST}/${WIN_NAME} not found, skipping latest-windows.json"
fi

# Checksums for every release asset (all files except manifests/checksums).
(
  cd "${DIST}"
  for f in *; do
    [[ -f "${f}" ]] || continue
    case "${f}" in
      SHA256SUMS|SHA256SUMS.tmp|latest-linux.json|latest-windows.json) continue ;;
    esac
    printf '%s\n' "${f}"
  done | sort > SHA256SUMS.tmp
  while IFS= read -r f; do
    sha256sum "${f}"
  done < SHA256SUMS.tmp > SHA256SUMS
  rm -f SHA256SUMS.tmp
)
echo "  created ${DIST}/SHA256SUMS"
