#!/usr/bin/env bash
# Offline: a local commit graph and a stub gh, never a GitHub repository.
set -euo pipefail
source "$(dirname "$0")/upstream-conflict.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q -b main
git config user.name test
git config user.email test@example.invalid
git -c commit.gpgsign=false commit -q --allow-empty -m base
git switch -qc upstream
git -c commit.gpgsign=false commit -q --allow-empty -m first
first=$(git rev-parse HEAD)
git -c commit.gpgsign=false commit -q --allow-empty -m second
second=$(git rev-parse HEAD)

GH_REPO=example/fork
# Emulate the filtered REST page and run the actual jq selection against it.
gh() {
  case "$1 $2" in
    'api --paginate')
      [[ $3 == "repos/$GH_REPO/issues?state=open&creator=github-actions%5Bbot%5D&per_page=100" && $4 == --jq ]] || return 1
      jq -r "$5" issues.json ;;
    'issue create'|'issue edit'|'issue close') printf '%s\n' "$@" >mutation ;;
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
git branch -f main "$first"
[[ $(pending_conflict) == 62 && ! -e mutation ]]
git branch -f main "$second"
git -c commit.gpgsign=false commit -q --allow-empty -m third
number=$(pending_conflict)
[[ -z $number ]]
expect_mutation issue close 62
# A failed listing must fail the run, not look like a missing tracker.
gh() { return 1; }
if pending_conflict; then exit 1; fi
printf 'Upstream conflict tracker tests passed.\n'
