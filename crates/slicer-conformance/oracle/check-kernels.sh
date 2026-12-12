#!/usr/bin/env bash
set -euo pipefail
oracle=${1:?usage: check-kernels.sh ORACLE}
dir=$(cd -- "$(dirname -- "$0")/../corpus/oracle" && pwd)
for corpus in "$dir/kernels.json" "$dir/fill-kernels.json"; do
    cases=$(jq -c '.cases[]' "$corpus")
    while IFS= read -r case; do
        name=$(jq -r '.name' <<<"$case")
        expected=$(jq -cS '.response' <<<"$case")
        actual=$(jq -c '.request' <<<"$case" | "$oracle" | jq -cS .)
        if [[ "$actual" != "$expected" ]]; then
            printf 'Mismatch: %s\nExpected: %s\nActual: %s\n' "$name" "$expected" "$actual" >&2
            exit 1
        fi
        printf 'ok: %s\n' "$name"
    done <<<"$cases"
done
