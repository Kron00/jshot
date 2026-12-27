#!/bin/bash
# Creates the self-signed "jshot Self-Signed" identity in its own keychain.
#
# macOS ties the Screen Recording permission to an app's signature. An ad-hoc
# signature changes with every build, so the permission would be lost each time.
# A fixed certificate keeps it. Run once per Mac that builds jshot.
set -euo pipefail

NAME="jshot Self-Signed"
KEYCHAIN="$HOME/Library/Keychains/jshot-signing.keychain-db"
PASS="jshot"   # for a throwaway key; the release key stays in GitHub's secrets

if security find-identity -p codesigning "$KEYCHAIN" 2>/dev/null | grep -q "$NAME"; then
  echo "Identity already exists in $KEYCHAIN"; exit 0
fi

P12="${1:-}"
P12_PASS="${2:-jshot}"
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT
if [ -z "$P12" ]; then
  P12="$WORK/jshot.p12"
  cat > "$WORK/req.cnf" <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $NAME
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF
  /usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 7300 -config "$WORK/req.cnf" \
    -keyout "$WORK/key.pem" -out "$WORK/cert.pem" 2>/dev/null
  /usr/bin/openssl pkcs12 -export -inkey "$WORK/key.pem" -in "$WORK/cert.pem" \
    -name "$NAME" -out "$P12" -passout "pass:$P12_PASS"
  [ -n "${EXPORT_P12:-}" ] && cp "$P12" "$EXPORT_P12"
fi

[ -f "$KEYCHAIN" ] || security create-keychain -p "$PASS" "$KEYCHAIN"
security unlock-keychain -p "$PASS" "$KEYCHAIN"
security set-keychain-settings "$KEYCHAIN"
security import "$P12" -k "$KEYCHAIN" -P "$P12_PASS" -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple: -s -k "$PASS" "$KEYCHAIN" >/dev/null 2>&1
echo "Created \"$NAME\" in $KEYCHAIN"
