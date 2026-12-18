#!/bin/sh
: "${COND_TICKET:?ticket is required}"
body=$(ovl_get "ticket-states/$(ovl_enc "$COND_TICKET")") || exit $?
if [ "$(printf '%s' "$body" | jq -r '.open')" = false ]; then
  echo "ticket $COND_TICKET closed at $(printf '%s' "$body" | jq -r '.closed')"
  exit 0
fi
echo "ticket $COND_TICKET is still open"
exit 1
