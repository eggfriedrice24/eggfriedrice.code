# shellcheck shell=bash
# The frame that CI's path filters share (rust-paths.sh, sandbox-paths.sh and
# app-paths.sh). A filter sets `name` and sources this file with its own arguments
# EVENT and BASE. On a scheduled or a manual run, when there is no usable BASE, and when
# no file changed, this file decides at once; otherwise it sets `changed` to the files
# that changed between BASE and HEAD, one per line. `decide VALUE REASON` prints
# `<name>=VALUE` for $GITHUB_OUTPUT and the reason on stderr, then ends the filter.

event="${1:?EVENT}"
base="${2:-}"

decide() {
    echo "$name=$1"
    echo "$name-paths: $2" >&2
    exit 0
}

case "$event" in
    schedule | workflow_dispatch) decide true "a $event run tests everything" ;;
esac
if [[ -z "$base" || "$base" =~ ^0+$ ]] || ! git cat-file -e "$base^{commit}" 2>/dev/null; then
    decide true "no base commit to compare with"
fi

changed="$(git diff --name-only "$base" HEAD)"
if [[ -z "$changed" ]]; then
    decide false "no file changed since $base"
fi
