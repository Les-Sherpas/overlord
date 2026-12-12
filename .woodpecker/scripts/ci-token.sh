# Sourced by a step that uses a GitHub App token a mint step of its workflow wrote (AGENTS.md "CI"): the step itself never
# holds the App's key. `ci_token <name>` prints the token in $CI_WORKSPACE/.ci-tokens/<name> and deletes the file, so no
# later step can read it; `ci_token <name> keep` leaves it for a later step of the same workflow.
ci_token() {
  local file="$CI_WORKSPACE/.ci-tokens/$1"
  [ -s "$file" ] || { echo "FATAL: no $1 token at $file: the workflow's mint step did not write it" >&2; return 1; }
  cat "$file"
  [ "${2:-}" = keep ] || rm -f "$file"
}
