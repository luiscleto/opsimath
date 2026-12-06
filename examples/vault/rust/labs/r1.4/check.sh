#!/bin/sh
set -eu
out=$(mktemp "${TMPDIR:-/tmp}/opsi-r1.4-XXXXXX")
trap "rm -f \"$out\"" EXIT
rustc --edition 2024 --test lib.rs -o "$out"
"$out"
