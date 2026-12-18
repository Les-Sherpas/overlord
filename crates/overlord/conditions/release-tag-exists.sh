#!/bin/sh
: "${COND_REPO:?repo is required}"
: "${COND_TAG:?tag is required}"
body=$(ovl_get tags "repo=$(ovl_enc "$COND_REPO")&tag=$(ovl_enc "$COND_TAG")") || exit $?
if [ "$(printf '%s' "$body" | jq -r '.exists')" = true ]; then
  echo "$COND_REPO has tag $COND_TAG ($(printf '%s' "$body" | jq -r '.sha // "unknown sha"'))"
  exit 0
fi
echo "$COND_REPO has no tag $COND_TAG yet"
exit 1
