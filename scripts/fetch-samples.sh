#!/usr/bin/env bash
# Downloads the source piano sample libraries Klavion is built around.
#
#   scripts/fetch-samples.sh [set ...]
#
# Sets: salamander iowa upright-kw in162 splendid maestro (default: all).
# Files go to $KLAVION_SOURCES, or <data dir>/sources:
#   macOS  ~/Library/Application Support/Klavion/sources
#   Linux  ${XDG_DATA_HOME:-~/.local/share}/klavion/sources
# Each set gets its own folder. Already-downloaded sets are skipped; delete a
# set's folder to fetch it again. Then run `cargo run --release --bin
# klavion-prep` to turn the sources into Klavion's piano libraries.
set -euo pipefail

case "$(uname -s)" in
  Darwin) DATA="$HOME/Library/Application Support/Klavion" ;;
  MINGW*|MSYS*|CYGWIN*) DATA="${APPDATA:-$HOME/AppData/Roaming}/Klavion" ;;
  *) DATA="${XDG_DATA_HOME:-$HOME/.local/share}/klavion" ;;
esac
SOURCES="${KLAVION_SOURCES:-$DATA/sources}"
mkdir -p "$SOURCES"

SETS=("$@")
[ ${#SETS[@]} -eq 0 ] && SETS=(salamander iowa upright-kw in162 splendid maestro)

say() { printf '\n== %s\n' "$*"; }

# curl that resumes partial files and retries dropped connections.
fetch() { curl -fL --retry 8 --retry-all-errors --retry-delay 3 -C - -o "$1" "$2"; }

# A GitHub repository's master branch as a zip, unpacked into $1.
github_zip() {
  local dir="$1" repo="$2"
  local zip="$SOURCES/$dir.zip"
  # codeload doesn't resume ranges reliably: start over on failure
  rm -f "$zip"
  curl -fL --retry 8 --retry-all-errors --retry-delay 3 -o "$zip" \
    "https://codeload.github.com/$repo/zip/refs/heads/master" || return 1
  rm -rf "$SOURCES/$dir.tmp" && mkdir -p "$SOURCES/$dir.tmp"
  unzip -q "$zip" -d "$SOURCES/$dir.tmp" || return 1
  mv "$SOURCES/$dir.tmp" "$SOURCES/$dir" || return 1
  rm -f "$zip"
}

done_already() {
  if [ -d "$SOURCES/$1" ]; then
    echo "already downloaded: $SOURCES/$1"
    return 0
  fi
  return 1
}

fetch_salamander() {
  say "Salamander Grand Piano V3 (Yamaha C5, Alexander Holm, CC-BY 3.0) ~730 MB"
  done_already salamander || github_zip salamander sfzinstruments/SalamanderGrandPiano
}

fetch_splendid() {
  say "Splendid Grand Piano (AKAI Steinway, public domain) ~75 MB"
  done_already splendid || github_zip splendid sfzinstruments/SplendidGrandPiano
}

fetch_maestro() {
  say "Maestro Concert Grand v2 (Yamaha CF-3, Mats Helgesson, free licence) ~260 MB"
  done_already maestro || github_zip maestro sfzinstruments/MatsHelgesson.MaestroConcertGrandPiano
}

fetch_upright_kw() {
  say "Upright Piano KW (Kawai upright, FreePats, CC0) ~35 MB"
  done_already upright-kw && return
  local archive="$SOURCES/upright-kw.7z"
  fetch "$archive" \
    "https://freepats.zenvoid.org/Piano/UprightPianoKW/UprightPianoKW-SFZ+FLAC-20220221.7z" || return 1
  rm -rf "$SOURCES/upright-kw.tmp" && mkdir -p "$SOURCES/upright-kw.tmp"
  # bsdtar (macOS tar, libarchive) reads 7-Zip; otherwise use 7z/7zz
  if tar --version 2>/dev/null | grep -q bsdtar; then
    tar -xf "$archive" -C "$SOURCES/upright-kw.tmp" || return 1
  elif command -v 7zz >/dev/null; then
    7zz x -y -o"$SOURCES/upright-kw.tmp" "$archive" >/dev/null || return 1
  elif command -v 7z >/dev/null; then
    7z x -y -o"$SOURCES/upright-kw.tmp" "$archive" >/dev/null || return 1
  else
    echo "need bsdtar, 7zz or 7z to unpack $archive" >&2
    return 1
  fi
  mv "$SOURCES/upright-kw.tmp" "$SOURCES/upright-kw" || return 1
  rm -f "$archive"
}

fetch_iowa() {
  say "University of Iowa MIS Steinway B (pp/mf/ff, free to use) ~1.3 GB"
  done_already iowa && return
  local base="https://theremin.music.uiowa.edu"
  local tmp="$SOURCES/iowa.tmp"
  mkdir -p "$tmp"
  local failed=0
  local list
  list="$(curl -fsL --retry 5 "$base/MISpiano.html")" || return 1
  printf '%s' "$list" \
    | grep -oE 'href="[^"]+\.aiff"' | sed -e 's/^href="//' -e 's/"$//' | sort -u \
    > "$tmp/files.txt"
  while read -r path; do
    local name="${path##*/}"
    [ -s "$tmp/$name" ] && continue
    echo "  $name"
    if fetch "$tmp/$name.part" "$base/${path// /%20}" 2>/dev/null; then
      mv "$tmp/$name.part" "$tmp/$name"
    else
      echo "  (failed: $name)"
      failed=1
    fi
  done < "$tmp/files.txt"
  if [ $failed -ne 0 ]; then
    echo "some Iowa files failed; run again to fetch the rest" >&2
    return 1
  fi
  rm -f "$tmp/files.txt"
  mv "$tmp" "$SOURCES/iowa" || return 1
}

fetch_in162() {
  say "Piano in 162 (Steinway B, Ivy Audio, free for any use) ~4.6 GB, BitTorrent only"
  done_already in162 && return
  local zip
  zip="$(ls "$SOURCES"/*162*sfz*.zip 2>/dev/null | head -1 || true)"
  if [ -z "$zip" ]; then
    local magnet="magnet:?xt=urn:btih:4c1609b3098a309a32b6ce848dc3711b5182d9c9&dn=Ivy%20Audio%20-%20Piano%20in%20162%20sfz.zip&tr=udp%3a%2f%2ftracker.opentrackr.org%3a1337%2fannounce&tr=udp%3a%2f%2fopen.demonii.com%3a1337%2fannounce&tr=udp%3a%2f%2ftracker.openbittorrent.com%3a80%2fannounce"
    if command -v aria2c >/dev/null; then
      # give up after 30 minutes without finishing
      aria2c --seed-time=0 --bt-stop-timeout=1800 --enable-dht=true \
        --dht-entry-point=dht.transmissionbt.com:6881 \
        --bt-tracker="udp://tracker.opentrackr.org:1337/announce,udp://open.stealth.si:80/announce,udp://tracker.torrent.eu.org:451/announce" \
        --dir="$SOURCES" "$magnet" || true
      zip="$(ls "$SOURCES"/*162*sfz*.zip 2>/dev/null | head -1 || true)"
    fi
    if [ -z "$zip" ]; then
      cat >&2 <<EOF
Piano in 162 is only distributed by BitTorrent (https://ivyaudio.com/Piano-in-162).
Install aria2 (brew install aria2) and run this again, or download the
"BitTorrent Download - SFZ" file with any torrent client and put
"Ivy Audio - Piano in 162 sfz.zip" in:
  $SOURCES
EOF
      return 1
    fi
  fi
  rm -rf "$SOURCES/in162.tmp" && mkdir -p "$SOURCES/in162.tmp"
  # Ivy Audio warns that some unarchivers damage these files; unzip is fine
  unzip -q "$zip" -d "$SOURCES/in162.tmp" || return 1
  mv "$SOURCES/in162.tmp" "$SOURCES/in162" || return 1
}

status=0
for set in "${SETS[@]}"; do
  case "$set" in
    salamander) fetch_salamander || status=1 ;;
    iowa) fetch_iowa || status=1 ;;
    upright-kw) fetch_upright_kw || status=1 ;;
    in162) fetch_in162 || status=1 ;;
    splendid) fetch_splendid || status=1 ;;
    maestro) fetch_maestro || status=1 ;;
    *) echo "unknown set: $set" >&2; status=1 ;;
  esac
done
say "sources in $SOURCES"
exit $status
