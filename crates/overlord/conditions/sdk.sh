# Overlord condition SDK (POSIX sh), prepended to every sh/bash condition script. It reaches overlordd through its
# public API only, with the read-scoped token in OVERLORD_TOKEN. `ovl_get ticket-states/my-slug` prints the JSON body; a 404
# (the named thing does not exist) ends the script with 3, any other failure with 2, both saying why on stderr. Inside
# `$(...)` only the subshell ends, so capture with `body=$(ovl_get ticket-states/my-slug) || exit $?`.

ovl_enc() {
  jq -rn --arg v "$1" '$v|@uri'
}

ovl_since() {
  printf '%s\n' "${OVERLORD_SINCE:-0}"
}

# ovl_get <path under /api> [extra query, e.g. "url=<encoded>"]: prints the JSON body.
ovl_get() {
  _ovl_url="$OVERLORD_URL/api/$1?project=$(ovl_enc "$OVERLORD_KEY")"
  if [ -n "${2:-}" ]; then
    _ovl_url="$_ovl_url&$2"
  fi
  _ovl_body="$(pwd)/.ovl-body"
  _ovl_code=$(curl -sS --max-time 30 -o "$_ovl_body" -w '%{http_code}' \
    -H "authorization: Bearer $OVERLORD_TOKEN" "$_ovl_url") || {
    echo "cannot reach overlordd at $OVERLORD_URL" >&2
    exit 2
  }
  case "$_ovl_code" in
    2??)
      cat "$_ovl_body"
      return 0
      ;;
    404)
      jq -r '.error // "not found"' "$_ovl_body" 2>/dev/null >&2 || echo "not found: $1" >&2
      exit 3
      ;;
    *)
      echo "overlordd answered $_ovl_code for $1: $(head -c 300 "$_ovl_body")" >&2
      exit 2
      ;;
  esac
}
