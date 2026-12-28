# Legacy per-SHA issues belong to #61.
pending_conflict() {
  local tracker
  tracker=$(gh api --paginate "repos/$GH_REPO/issues?state=open&creator=github-actions%5Bbot%5D&per_page=100" \
    --jq '.[] | select(.pull_request == null and (.title | test("^Upstream sync conflict at [0-9a-f]{40}$")))
              | .number') || return 1
  [[ -n $tracker ]] || return 0
  printf '%s\n' "${tracker%%$'\n'*}"
}

report_conflict() {
  local number=$1 sha=$2 body=$3
  local action=(create)
  if [[ -n $number ]]; then action=(edit "$number"); fi
  gh issue "${action[@]}" --title "Upstream sync conflict at $sha" --body "$body"
}
