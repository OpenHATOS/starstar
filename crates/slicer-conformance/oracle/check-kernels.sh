#!/usr/bin/env bash
set -euo pipefail
oracle=${1:?usage: check-kernels.sh ORACLE}
dir=$(cd -- "$(dirname -- "$0")/../corpus/oracle" && pwd)
for corpus in "$dir/kernels.json" "$dir/fill-kernels.json"; do
    cases=$(jq -c '.cases[]' "$corpus")
    while IFS= read -r case; do
        name=$(jq -r '.name' <<<"$case")
        expected=$(jq -cS '.response' <<<"$case")
        if ! actual=$(jq -c '.request' <<<"$case" | "$oracle"); then
            printf 'Oracle failed: %s\nResponse: %s\n' "$name" "$actual" >&2
            exit 1
        fi
        actual=$(jq -cS . <<<"$actual")
        if [[ "$actual" != "$expected" ]]; then
            printf 'Mismatch: %s\nExpected: %s\nActual: %s\n' "$name" "$expected" "$actual" >&2
            exit 1
        fi
        printf 'ok: %s\n' "$name"
    done <<<"$cases"
done
