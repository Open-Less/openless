#!/usr/bin/env bash
# Validate a HarmonyOS signing directory (p12/cer/p7b): check-harmony-signing.sh <signing-dir> [release|test|debug]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARMONY_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
signing=${1:-}
prefix=${2:-release}
[ -n "$signing" ] || {
  echo "usage: $0 <signing-dir> [release|test|debug]" >&2
  exit 2
}
[ -d "$signing" ] || {
  echo "error: $signing is not a directory" >&2
  exit 2
}
case "$prefix" in
  release | test | debug) ;;
  *)
    echo "error: signing channel must be release, test, or debug; got '$prefix'" >&2
    exit 2
    ;;
esac

for tool in keytool openssl python3; do
  command -v "$tool" > /dev/null 2>&1 || {
    echo "error: required tool '$tool' not found on PATH" >&2
    exit 1
  }
done

failures=0
ok() { echo "  ok    $*"; }
bad() {
  echo "  FAIL  $*" >&2
  failures=$((failures + 1))
}
warn() { echo "  warn  $*"; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo "signing directory: $signing (channel: $prefix)"

for extension in p12 cer p7b; do
  file="$signing/$prefix.$extension"
  if [ -s "$file" ]; then ok "$prefix.$extension present"; else bad "missing or empty $file"; fi
done
[ "$failures" -eq 0 ] || {
  echo "cannot continue without the three files" >&2
  exit 1
}

password=${HARMONY_KEYSTORE_PASSWORD:-}
if [ -z "$password" ] && [ -f "$signing/keystore-password" ]; then
  password=$(tr -d '\r\n' < "$signing/keystore-password")
fi
[ -n "$password" ] || {
  bad "no password: set HARMONY_KEYSTORE_PASSWORD or write $signing/keystore-password"
  exit 1
}

if keytool -list -keystore "$signing/$prefix.p12" -storetype PKCS12 \
  -storepass "$password" > "$work/aliases.txt" 2> "$work/keytool.err"; then
  ok "keystore opens with the stored password"
else
  bad "keystore rejects the password ($(tail -1 "$work/keytool.err" | tr -d '\r'))"
  echo >&2
  echo "FAILED: cannot read the keystore" >&2
  exit 1
fi

aliases=$(sed -n 's/^\([^,]*\),.*/\1/p' "$work/aliases.txt" | sed 's/^[[:space:]]*//' | grep -v '^$' || true)
requested=${HARMONY_KEY_ALIAS:-harmony-$prefix}
alias=""
if [ -z "$aliases" ]; then
  bad "no key aliases found in keystore $signing/$prefix.p12"
elif printf '%s\n' "$aliases" | grep -qx "$requested"; then
  ok "alias '$requested' is in the keystore"
  alias=$requested
elif [ "$(printf '%s\n' "$aliases" | wc -l | tr -d ' ')" -eq 1 ]; then
  alias=$(printf '%s\n' "$aliases" | head -1)
  warn "alias '$requested' not found, using the only alias present: '$alias'"
else
  alias=$(printf '%s\n' "$aliases" | head -1)
  bad "alias '$requested' not in the keystore (found: $(printf '%s' "$aliases" | tr '\n' ' '))"
fi

if [ -n "$alias" ]; then
  keytool -exportcert -rfc -keystore "$signing/$prefix.p12" -storetype PKCS12 \
    -storepass "$password" -alias "$alias" > "$work/keystore.pem" 2> /dev/null \
    || bad "cannot export the certificate of alias '$alias'"
fi

if [ -s "$work/keystore.pem" ]; then
  python3 "$SCRIPT_DIR/harmony-signing-report.py" \
    "$signing/$prefix.cer" "$work/keystore.pem" "$signing/$prefix.p7b" \
    || failures=$((failures + 1))
fi

if openssl cms -verify -noverify -inform DER -in "$signing/$prefix.p7b" \
  -out "$work/profile.json" 2> "$work/cms.err"; then
  ok "profile opens"
  python3 "$SCRIPT_DIR/harmony-profile-report.py" \
    "$work/profile.json" "$HARMONY_ROOT/AppScope/app.json5" "$prefix" \
    || failures=$((failures + 1))
else
  bad "cannot read $prefix.p7b ($(tail -1 "$work/cms.err" | tr -d '\r'))"
fi

echo
if [ "$failures" -gt 0 ]; then
  echo "FAILED: $failures problem(s) in $signing" >&2
  exit 1
fi
echo "PASS: $signing/$prefix.{p12,cer,p7b} are consistent and current"
