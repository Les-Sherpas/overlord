#!/bin/sh
# share-tree [--dry-run] <operation> <arguments>: the recursive permission changes of docker/server/setup, run as
# root. Each operation only adds or removes the bits it names, so a second run changes nothing; links are never followed
# nor changed; a path that does not exist is skipped. Prints `<path>: <n> changed` for each path where it changed
# something (would change, with --dry-run), nothing when everything is in place.
#
#   group <group> <r|rw> <setgid|-> <path> [--skip <name>]...
#       every entry under <path>, <path> included: group <group>; directories g+rx (rw: g+rwx), regular files g+r
#       (rw: g+rw), and g+x where the owner has x; directories setgid with `setgid`. An entry named by --skip (a file
#       holding a credential) is left as it is, and so is everything under it.
#   private-contents <path>
#       every entry under <path>, <path> itself excluded: o-rwx.
#   private-except <dir> [<kept name>]...
#       each direct entry of <dir> but the kept ones: o-rwx (not recursive: a directory closed to others closes what it holds).
#   shared-repos <dir>
#       each repository directly under <dir> (one with a .git directory): core.sharedRepository=group in its config,
#       written as the config file's owner so the file keeps its owner.
set -eu
dry=0
if [ "${1:-}" = --dry-run ]; then dry=1; shift; fi
op=${1:?operation}
shift
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
total=0

# apply <chmod or chgrp arguments...> -- <find arguments...>: runs the change on every entry find selects, counting them.
apply() {
  change=''
  while [ "$1" != -- ]; do change="$change $1"; shift; done
  shift
  if [ "$dry" = 1 ]; then
    find "$@" -print >"$tmp"
  else
    # shellcheck disable=SC2086 # $change is the command and its options, split on purpose.
    find "$@" -exec $change {} + -print >"$tmp"
  fi
  total=$((total + $(wc -l <"$tmp")))
}

report() {
  if [ "$total" -gt 0 ]; then echo "$1: $total changed"; fi
  total=0
}

case $op in
group)
  group=$1 access=$2 setgid=$3 root=$4
  shift 4
  [ -e "$root" ] || exit 0
  prune=''
  while [ $# -gt 0 ]; do
    [ "$1" = --skip ] || { echo "share-tree: expected --skip, got $1" >&2; exit 2; }
    prune="$prune -name $2 -o"
    shift 2
  done
  # `<root> \( -name a -o -name b -o -false \) -prune -o ! -type l <test>`: the skipped names and what is under them
  # match nothing, links never.
  set -f
  # shellcheck disable=SC2086
  set -- "$root" \( $prune -false \) -prune -o ! -type l
  set +f
  if [ "$access" = rw ]; then dir_bits=0070 file_bits=0060 dir_mode=g+rwx file_mode=g+rw; else
    dir_bits=0050 file_bits=0040 dir_mode=g+rx file_mode=g+r; fi
  # find refuses `-group` with a group the host does not have: in a dry run before the play made it, every entry counts.
  if find "$root" -prune -group "$group" >/dev/null 2>&1; then
    apply chgrp -h "$group" -- "$@" ! -group "$group"
  elif [ "$dry" = 1 ]; then
    apply : -- "$@"
  else
    echo "share-tree: no group $group" >&2
    exit 1
  fi
  apply chmod "$dir_mode" -- "$@" -type d ! -perm -"$dir_bits"
  if [ "$setgid" = setgid ]; then apply chmod g+s -- "$@" -type d ! -perm -2000; fi
  apply chmod "$file_mode" -- "$@" -type f ! -perm -"$file_bits"
  apply chmod g+x -- "$@" -type f -perm -0100 ! -perm -0010
  report "$root"
  ;;
private-contents)
  root=$1
  [ -d "$root" ] || exit 0
  apply chmod o-rwx -- "$root" -mindepth 1 ! -type l \( -perm -0001 -o -perm -0002 -o -perm -0004 \)
  report "$root"
  ;;
private-except)
  dir=$1
  shift
  [ -d "$dir" ] || exit 0
  kept=" $* "
  for f in "$dir"/* "$dir"/.[!.]* "$dir"/..?*; do
    [ -e "$f" ] && [ ! -L "$f" ] || continue
    case $kept in *" ${f##*/} "*) continue ;; esac
    apply chmod o-rwx -- "$f" -prune \( -perm -0001 -o -perm -0002 -o -perm -0004 \)
  done
  report "$dir"
  ;;
shared-repos)
  dir=$1
  [ -d "$dir" ] || exit 0
  for repo in "$dir"/*/; do
    config=${repo}.git/config
    [ -f "$config" ] && [ ! -L "$config" ] || continue
    [ "$(git config --file "$config" --get core.sharedRepository || true)" = group ] && continue
    total=$((total + 1))
    [ "$dry" = 1 ] && continue
    if [ "$(id -u)" = 0 ] && [ "$(stat -c %U "$config")" != root ]; then
      runuser -u "$(stat -c %U "$config")" -- git config --file "$config" core.sharedRepository group
    else
      git config --file "$config" core.sharedRepository group
    fi
  done
  report "$dir"
  ;;
*)
  echo "share-tree: unknown operation $op" >&2
  exit 2
  ;;
esac
