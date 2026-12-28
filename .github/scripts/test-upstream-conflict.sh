#!/usr/bin/env bash
# Offline: a stub gh, never a GitHub repository.
set -euo pipefail
source "$(dirname "$0")/upstream-conflict.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
first=1111111111111111111111111111111111111111
second=2222222222222222222222222222222222222222

GH_REPO=example/fork
# Emulate the filtered REST page and run the actual jq selection against it.
gh() {
  case "$1 $2" in
    'api --paginate')
      [[ $3 == "repos/$GH_REPO/issues?state=open&creator=github-actions%5Bbot%5D&per_page=100" && $4 == --jq ]] || return 1
      jq -r "$5" issues.json ;;
    'issue create'|'issue edit') printf '%s\n' "$@" >mutation ;;
    *) return 1 ;;
  esac
}
page() {
  jq -n --arg sha "$1" '[{number:61, title:("Upstream sync conflict at " + $sha),pull_request:{}},
    {number:60,title:"Upstream Spotifast abcdef12 conflicts with the fork"}] +
    (if $sha == "" then [] else [{number:62,title:("Upstream sync conflict at " + $sha)}] end)' >issues.json
}
expect_mutation() { diff -u <(printf '%s\n' "$@") mutation; rm mutation; }

page ''
number=$(pending_conflict)
[[ -z $number && ! -e mutation ]]
report_conflict "$number" "$first" 'first files'
expect_mutation issue create --title "Upstream sync conflict at $first" --body 'first files'
page "$first"
number=$(pending_conflict)
[[ $number == 62 && ! -e mutation ]]
report_conflict "$number" "$second" 'new files'
expect_mutation issue edit 62 --title "Upstream sync conflict at $second" --body 'new files'
page "$second"
[[ $(pending_conflict) == 62 && ! -e mutation ]]
# A failed listing must fail the run, not look like a missing tracker.
gh() { return 1; }
if pending_conflict; then exit 1; fi
printf 'Upstream conflict tracker tests passed.\n'
