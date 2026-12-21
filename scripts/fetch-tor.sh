#!/usr/bin/env bash
# Downloads the pinned Tor Expert Bundle for Linux (x86_64) used by Bun's
# built-in Tor mode. The archive is verified against a pinned SHA-256; the
# extracted runtime lives in vendor/tor-linux (gitignored).
set -euo pipefail

VERSION="16.0.4"
URL="https://dist.torproject.org/torbrowser/${VERSION}/tor-expert-bundle-linux-x86_64-${VERSION}.tar.gz"
SHA256="a5ac5838df392c793e98170ff86b4de01d85e9ac11a6471e5c8b6b60c83fc6c7"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST="${ROOT}/vendor/tor-linux"
STAMP="${DEST}/.version"

if [[ -f "${STAMP}" && -f "${DEST}/tor" ]]; then
  if [[ "$(cat "${STAMP}")" == "${VERSION} ${SHA256}" ]]; then
    echo "tor: vendor/tor-linux is up to date (Tor Expert Bundle ${VERSION})"
    exit 0
  fi
fi

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP}"' EXIT
ARCHIVE="${TMP}/tor-expert-bundle.tar.gz"

echo "tor: downloading Tor Expert Bundle ${VERSION}..."
if command -v curl >/dev/null 2>&1; then
  curl -fsSL --retry 3 --max-time 300 -o "${ARCHIVE}" "${URL}"
else
  wget -q -O "${ARCHIVE}" "${URL}"
fi

ACTUAL="$(sha256sum "${ARCHIVE}" | awk '{print $1}')"
if [[ "${ACTUAL}" != "${SHA256}" ]]; then
  echo "tor: archive SHA-256 mismatch: expected ${SHA256}, got ${ACTUAL}" >&2
  exit 1
fi

mkdir -p "${TMP}/extract"
tar -xzf "${ARCHIVE}" -C "${TMP}/extract" \
  tor/tor tor/libcrypto.so.3 tor/libevent-2.1.so.7 tor/libssl.so.3 \
  data/geoip data/geoip6 data/torrc-defaults \
  docs/tor.txt docs/libevent.txt docs/openssl.txt

rm -rf "${DEST}"
mkdir -p "${DEST}/licenses"
cp "${TMP}/extract/tor/tor" "${DEST}/tor"
chmod +x "${DEST}/tor"
cp "${TMP}/extract/tor/libcrypto.so.3" "${DEST}/libcrypto.so.3"
cp "${TMP}/extract/tor/libevent-2.1.so.7" "${DEST}/libevent-2.1.so.7"
cp "${TMP}/extract/tor/libssl.so.3" "${DEST}/libssl.so.3"
cp "${TMP}/extract/data/geoip" "${DEST}/geoip"
cp "${TMP}/extract/data/geoip6" "${DEST}/geoip6"
cp "${TMP}/extract/data/torrc-defaults" "${DEST}/torrc-defaults"
for doc in tor.txt libevent.txt openssl.txt; do
  cp "${TMP}/extract/docs/${doc}" "${DEST}/licenses/${doc}"
done
printf '%s %s\n' "${VERSION}" "${SHA256}" > "${STAMP}"
echo "tor: extracted to ${DEST} (Tor Expert Bundle ${VERSION})"
