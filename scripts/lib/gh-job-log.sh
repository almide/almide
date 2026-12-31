# gh_job_log REPO JOB_ID prints one Actions job's log.
# A gh that has --allow-escape-sequences refuses a coloured log without it, so a
# caller that drops the error reads an empty log.
gh_job_log() {
  local esc=""
  if [[ "$(gh api --help 2>&1)" == *--allow-escape-sequences* ]]; then
    esc="--allow-escape-sequences"
  fi
  # shellcheck disable=SC2086
  gh api $esc "repos/$1/actions/jobs/$2/logs"
}
