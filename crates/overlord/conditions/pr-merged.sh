#!/bin/sh
: "${COND_PR:?pr is required}"
body=$(ovl_get pulls "url=$(ovl_enc "$COND_PR")") || exit $?
state=$(printf '%s' "$body" | jq -r '.state')
case "$state" in
  merged)
    echo "$COND_PR is merged ($(printf '%s' "$body" | jq -r '.merge_commit // "no merge commit"'))"
    exit 0
    ;;
  open)
    echo "$COND_PR is still open"
    exit 1
    ;;
  closed)
    echo "$COND_PR was closed without merging"
    exit 4
    ;;
esac
echo "$COND_PR has an unknown state: $state" >&2
exit 2
