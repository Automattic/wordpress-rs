#!/usr/bin/env bash
set -eu

run_job() { echo false; exit 0; }

[[ "${PIPELINE:-pipeline.yml}" == pipeline.yml && -z ${BUILDKITE_TAG:-} ]] || run_job
[[ -z ${NEW_VERSION:-} ]] || run_job
[[ -n ${2:-} ]] || run_job

patterns=('README.md' 'CHANGELOG.md' 'Documentation/*.md' '.github/dependabot.yml' '.github/CODEOWNERS')
case "$1" in
  core) patterns+=('native/swift/*' 'native/kotlin/*') ;;
  swift) patterns+=('native/kotlin/*') ;;
  kotlin) patterns+=('native/swift/*') ;;
  *) exit 15 ;;
esac

check_changed_files --base "$2" --all-match "${patterns[@]}" >&2 || run_job
echo 'No relevant files changed'
