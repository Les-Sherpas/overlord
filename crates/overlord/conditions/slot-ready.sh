#!/bin/sh
: "${COND_SLOT:?slot is required}"
body=$(ovl_get "merge/slots/$(ovl_enc "$COND_SLOT")") || exit $?
state=$(printf '%s' "$body" | jq -r '.state')
case "$state" in
  ready | called | landing | merged)
    echo "merge slot $COND_SLOT is $state"
    exit 0
    ;;
  cancelled | expired)
    echo "merge slot $COND_SLOT is $state"
    exit 4
    ;;
esac
echo "merge slot $COND_SLOT is $state"
exit 1
