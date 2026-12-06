#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/.." || exit 2

# shellcheck source=lib/readme-freshness.sh
. "$here/lib/readme-freshness.sh"

if readme_freshness_report; then
  echo "readme-freshness: every measured section is within $README_FRESHNESS_MAX_DAYS days."
else
  exit 1
fi
