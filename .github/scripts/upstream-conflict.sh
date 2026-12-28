# Sourced before attempting the merge so the tracker always checks main,
# never the bot's unmerged sync branch. Legacy per-SHA issues belong to #61.
pending_conflict() {
  local tracker number sha
  tracker=$(gh api --paginate "repos/$GH_REPO/issues?state=open&creator=github-actions%5Bbot%5D&per_page=100" \
    --jq '.[] | select(.pull_request == null and (.title | test("^Upstream sync conflict at [0-9a-f]{40}$")))
              | [.number, (.title | split(" ") | last)] | @tsv') || return 1
  [[ -n $tracker ]] || return 0
  read -r number sha <<< "$tracker"
  if git merge-base --is-ancestor "$sha" main; then
    gh issue close "$number" >&2
  else
    printf '%s\n' "$number"
  fi
}

report_conflict() {
  local number=$1 sha=$2 body=$3
  local action=(create)
  if [[ -n $number ]]; then action=(edit "$number"); fi
  gh issue "${action[@]}" --title "Upstream sync conflict at $sha" --body "$body"
}
