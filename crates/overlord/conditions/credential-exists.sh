#!/bin/sh
: "${COND_SCOPE:?scope is required}"
: "${COND_NAME:?name is required}"
body=$(ovl_get "credentials/$(ovl_enc "$COND_SCOPE")/$(ovl_enc "$COND_NAME")") || exit $?
if [ "$(printf '%s' "$body" | jq -r '.exists')" = true ]; then
  echo "credential $COND_SCOPE/$COND_NAME holds a value"
  exit 0
fi
echo "credential $COND_SCOPE/$COND_NAME has no value yet"
exit 1
