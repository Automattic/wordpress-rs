#!/usr/bin/env bash
set -eu

run_job() { echo false; exit 0; }

patterns=('README.md' 'CHANGELOG.md' 'Documentation/*.md' '.github/dependabot.yml' '.github/CODEOWNERS')
case "${1:-}" in
  core) patterns+=('native/swift/*' 'native/kotlin/*') ;;
  swift) patterns+=('native/kotlin/*') ;;
  kotlin) patterns+=('native/swift/*') ;;
  *) echo "Unknown job type: ${1:-}" >&2; exit 15 ;;
esac
[[ -n ${2:-} ]] || run_job

check_changed_files --base "$2" --all-match "${patterns[@]}" >&2 || run_job
echo 'No relevant files changed'
