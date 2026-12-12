#!/usr/bin/env bash
set -Eeuo pipefail
recovery="$(mktemp -d)"
trap 'rm -rf "${recovery}"' EXIT
base="$(cat deploy/recovery-base)"
if ! git cat-file -e "${base}^{commit}" 2>/dev/null; then
  git fetch origin "${base}"
fi
bash deploy/scripts/prepare-recovery.sh "${recovery}"
docker buildx build --target backend --push \
  --cache-from "type=registry,ref=${IMAGE}:cache-deps" \
  --label "io.tradstry.recovery-base=${base}" \
  --label "io.tradstry.recovery-for=${SEMAPHORE_GIT_SHA}" \
  --tag "${IMAGE}:recovery-${SEMAPHORE_GIT_SHA}" \
  "${recovery}"
