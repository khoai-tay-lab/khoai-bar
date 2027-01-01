#!/usr/bin/env bash
set -euo pipefail

ICON_DIR="assets/icons"
BASE_URL="https://raw.githubusercontent.com/lucide-icons/lucide/main/icons"

DEFAULT_ICONS=(
  battery
  battery-charging
  wifi
  bluetooth
  volume
  volume-1
  volume-2
  volume-x
  sun
  settings
  lock
  power
  camera
  gauge
  moon
  keyboard
  plane
  rotate-cw
  chevron-right
)

if [ "$#" -gt 0 ]; then
  ICONS=("$@")
else
  ICONS=("${DEFAULT_ICONS[@]}")
fi

mkdir -p "$ICON_DIR"

for name in "${ICONS[@]}"; do
  target="${ICON_DIR}/${name}.svg"
  if [ -s "$target" ]; then
    continue
  fi

  curl -fsSL "${BASE_URL}/${name}.svg" -o "$target"
  echo "fetched ${name}.svg"
done