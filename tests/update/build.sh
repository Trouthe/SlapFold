#!/bin/bash
# Builds an old and a new Slapfold that look for updates on this machine, with keys made just for this test.
# None of these settings are in the app people get.
set -euo pipefail
cd "$(dirname "$0")/../.."
rm -rf out && mkdir -p out/old out/new out/site out/shots
for k in right wrong; do npx tauri signer generate --ci -w out/$k.key > /dev/null; done
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=
TAURI_SIGNING_PRIVATE_KEY=$(cat out/right.key)
export TAURI_SIGNING_PRIVATE_KEY

made=src-tauri/target/release/bundle
build() { # VERSION
  node -e '
    const [version, pubkey] = process.argv.slice(1);
    const updater = { pubkey, endpoints: ["http://127.0.0.1:8765/latest.json"], dangerousInsecureTransportProtocol: true };
    console.log(JSON.stringify({ version, bundle: { createUpdaterArtifacts: true }, plugins: { updater } }));
  ' "$1" "$(cat out/right.key.pub)" > out/test.json
  rm -rf $made
  npx tauri build --config out/test.json
}
build 0.1.1
cp $made/macos/*.tar.gz* $made/nsis/*.exe* $made/appimage/*.AppImage* out/new/ 2> /dev/null || true
build 0.1.0
cp -R $made/macos/*.app $made/nsis/*.exe $made/appimage/*.AppImage out/old/ 2> /dev/null || true

file=$(ls out/new/* | grep -v '\.sig$')
cp "$file" out/site/
news() { SOME_SYSTEMS=1 node scripts/latest.js "$1" http://127.0.0.1:8765 "$file"; }
news 0.1.1 > out/good.json
# The right file, but announced as something newer than it was signed for.
news 0.1.2 > out/renamed.json
# The right file, signed by someone else.
TAURI_SIGNING_PRIVATE_KEY=$(cat out/wrong.key) npx tauri signer sign --app-version 0.1.1 "$file" > /dev/null
news 0.1.1 > out/forged.json
ls -l out/old out/site
