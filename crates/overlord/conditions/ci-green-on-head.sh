#!/bin/sh
: "${COND_PR:?pr is required}"
body=$(ovl_get pulls "url=$(ovl_enc "$COND_PR")") || exit $?
checks=$(printf '%s' "$body" | jq -r '.checks')
head=$(printf '%s' "$body" | jq -r '.head | .[0:12]')
case "$checks" in
  passed)
    echo "checks passed on $head of $COND_PR"
    exit 0
    ;;
  failed)
    echo "checks failed on $head of $COND_PR: $(printf '%s' "$body" | jq -r '.failed | join(", ")')"
    exit 4
    ;;
  pending | none)
    echo "checks are $checks on $head of $COND_PR"
    exit 1
    ;;
esac
echo "$COND_PR has unknown checks: $checks" >&2
exit 2
