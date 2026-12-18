#!/bin/sh
: "${COND_NODE:?node is required}"
: "${COND_VERSION:?version is required}"
body=$(ovl_get "nodes/$(ovl_enc "$COND_NODE")") || exit $?
if [ "$(printf '%s' "$body" | jq -r '.enrolled and .online')" != true ]; then
  echo "node $COND_NODE is not online"
  exit 1
fi
have=$(printf '%s' "$body" | jq -r '.version // empty')
if [ -z "$have" ]; then
  echo "node $COND_NODE has not named its version"
  exit 1
fi
lowest=$(printf '%s\n%s\n' "$COND_VERSION" "$have" | sort -V | head -n 1)
if [ "$lowest" = "$COND_VERSION" ]; then
  echo "node $COND_NODE runs $have (wanted at least $COND_VERSION)"
  exit 0
fi
echo "node $COND_NODE runs $have (wanted at least $COND_VERSION)"
exit 1
