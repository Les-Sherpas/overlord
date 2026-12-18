#!/bin/sh
: "${COND_SESSION:?session is required}"
body=$(ovl_get "sessions/$(ovl_enc "$COND_SESSION")/turn") || exit $?
if printf '%s' "$body" | jq -e --argjson since "$(ovl_since)" '(.turn_started_ts // 0) > $since' >/dev/null; then
  echo "session $COND_SESSION started a turn at $(printf '%s' "$body" | jq -r '.turn_started')"
  exit 0
fi
echo "session $COND_SESSION has not started a turn since the card was raised"
exit 1
