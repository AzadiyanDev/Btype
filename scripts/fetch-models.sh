#!/usr/bin/env sh
set -eu

DEST="apps/desktop/src-tauri/resources/models"
BASE_URL="https://raw.githubusercontent.com/dkaraush/tinyasr/main/models"

mkdir -p "$DEST"

fetch() {
  file="$1"
  target="$DEST/$file"
  if [ -s "$target" ]; then
    echo "[models] already staged: $target"
    return 0
  fi
  echo "[models] downloading $file..."
  curl -fSL --retry 3 -o "$target.tmp" "$BASE_URL/$file"
  mv "$target.tmp" "$target"
}

fetch "fa.tzf.gz"
fetch "en-fa.tzf.gz"
fetch "silero_vad.onnx.gz"

echo "[models] ready in $DEST:"
ls -lh "$DEST"
