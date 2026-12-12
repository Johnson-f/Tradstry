#!/usr/bin/env bash
# Deploys one commit of master with its image, on the VPS. Semaphore's deploy
# pipeline runs it through ssh-deploy-command.sh, passing a read-only registry
# user and token on stdin. On any failure it restores the previous commit and
# image.

set -Eeuo pipefail
umask 077

DEPLOY_DIR="${DEPLOY_DIR:-/srv/tradstry}"
COMMIT_SHA="${1:-}"
IMAGE_TAG="${2:-}"
LOCK_FILE="${DEPLOY_DIR}/.deploy.lock"
DEPLOY_ENV="${DEPLOY_DIR}/deploy/deploy.env"
PREVIOUS_ENV="${DEPLOY_DIR}/deploy/deploy.env.previous"
RECOVERY_TAG=""
MIGRATIONS_STARTED=false

REGISTRY_USER=""
REGISTRY_TOKEN=""
if [[ ! -t 0 ]]; then
  IFS= read -r REGISTRY_USER || true
  IFS= read -r REGISTRY_TOKEN || true
fi

# The registry login lives in a throwaway config, so no credential outlasts
# this deploy.
DOCKER_CONFIG="$(mktemp -d)"
export DOCKER_CONFIG
trap 'rm -rf "${DOCKER_CONFIG}"' EXIT

compose() {
  docker compose \
    --env-file deploy/.env \
    --env-file deploy/deploy.env \
    -f deploy/compose.yml \
    "$@"
}

# Keeps this release's image and the previous one (the rollback target).
prune_old_images() {
  local keep_previous="$1" repo tag
  repo="$(compose config --images | grep ":${IMAGE_TAG}\$" | sed 's/:[^:]*$//')"
  docker image ls "${repo}" --format '{{.Tag}}' | while read -r tag; do
    if [[ "${tag}" == "${IMAGE_TAG}" || "${tag}" == "${keep_previous}" || "${tag}" == "${RECOVERY_TAG}" || "${tag}" == "<none>" ]]; then
      continue
    fi
    docker image rm "${repo}:${tag}" >/dev/null 2>&1 || echo "Kept ${repo}:${tag}; it is still in use."
  done
  docker image prune --force >/dev/null
}

if [[ ! "${COMMIT_SHA}" =~ ^[0-9a-f]{40}$ ]]; then
  echo "Error: the commit must be a full 40-character Git SHA." >&2
  exit 2
fi
if [[ "${IMAGE_TAG}" != "sha-${COMMIT_SHA}" ]]; then
  echo "Error: the image tag must be sha-<commit>." >&2
  exit 2
fi

cd "${DEPLOY_DIR}"

exec 9>"${LOCK_FILE}"
if ! flock -n 9; then
  echo "Error: another deployment is running." >&2
  exit 3
fi

if ! git diff --quiet || ! git diff --cached --quiet; then
  echo "Error: tracked files on the server checkout have local changes." >&2
  exit 4
fi

echo "Fetching ${COMMIT_SHA}..."
git fetch --quiet origin master:refs/remotes/origin/master
git cat-file -e "${COMMIT_SHA}^{commit}"
if ! git merge-base --is-ancestor "${COMMIT_SHA}" origin/master; then
  echo "Error: ${COMMIT_SHA} is not on origin/master." >&2
  exit 5
fi

PREVIOUS_COMMIT="$(git rev-parse HEAD)"
PREVIOUS_TAG=""
if [[ -f "${DEPLOY_ENV}" ]]; then
  PREVIOUS_TAG="$(sed -n 's/^DEPLOY_TAG=//p' "${DEPLOY_ENV}" | tail -1)"
  cp "${DEPLOY_ENV}" "${PREVIOUS_ENV}"
fi

rollback() {
  local status=$?
  trap - ERR
  if [[ -z "${PREVIOUS_TAG}" ]]; then
    echo "Deployment failed. This was the first deployment, so there is nothing to restore." >&2
    exit "${status}"
  fi
  echo "Deployment failed; restoring ${PREVIOUS_COMMIT} with ${PREVIOUS_TAG}..." >&2
  git checkout --quiet --detach "${PREVIOUS_COMMIT}" || true
  cp "${PREVIOUS_ENV}" "${DEPLOY_ENV}" || true
  if [[ "${MIGRATIONS_STARTED}" == true && -n "${RECOVERY_TAG}" ]]; then
    sed "s/^DEPLOY_TAG=.*/DEPLOY_TAG=${RECOVERY_TAG}/" "${PREVIOUS_ENV}" > "${DEPLOY_ENV}"
  fi
  if ! compose up -d --remove-orphans --wait --wait-timeout 180; then
    echo "Recovery failed. Inspect services before accepting traffic." >&2
    exit "${status}"
  fi
  compose exec -T caddy caddy reload --config /etc/caddy/Caddyfile || true
  compose exec -T backend /tradstry healthcheck || echo "Recovery health check failed." >&2
  exit "${status}"
}
trap rollback ERR

git checkout --quiet --detach "${COMMIT_SHA}"
printf 'DEPLOY_TAG=%s\n' "${IMAGE_TAG}" >"${DEPLOY_ENV}"

echo "Validating configuration..."
compose config --quiet

echo "Pulling ${IMAGE_TAG}..."
if [[ -n "${REGISTRY_TOKEN}" ]]; then
  printf '%s' "${REGISTRY_TOKEN}" | docker login ghcr.io --username "${REGISTRY_USER}" --password-stdin >/dev/null
fi
compose pull backend

if [[ -n "${PREVIOUS_TAG}" ]] && ! git diff --quiet "${PREVIOUS_COMMIT}" "${COMMIT_SHA}" -- backend/migrations; then
  expected_base="$(cat deploy/recovery-base)"
  if [[ "${expected_base}" != "${PREVIOUS_COMMIT}" ]]; then
    echo "Recovery source differs from the running release. Build and verify its recovery image first." >&2
    false
  fi
  RECOVERY_TAG="recovery-${COMMIT_SHA}"
  recovery_image="ghcr.io/johnson-f/tradstry-backend:${RECOVERY_TAG}"
  docker pull "${recovery_image}"
  [[ "$(docker inspect --format '{{index .Config.Labels "io.tradstry.recovery-base"}}' "${recovery_image}")" == "${PREVIOUS_COMMIT}" ]]
  [[ "$(docker inspect --format '{{index .Config.Labels "io.tradstry.recovery-for"}}' "${recovery_image}")" == "${COMMIT_SHA}" ]]

  mkdir -p "${DEPLOY_DIR}/backups"
  backup="${DEPLOY_DIR}/backups/pre-${COMMIT_SHA}.dump"
  echo "Saving the database before migration..."
  compose exec -T postgres pg_dump -U tradstry -d tradstry --format=custom > "${backup}.tmp"
  compose exec -T postgres pg_restore --list < "${backup}.tmp" >/dev/null
  mv "${backup}.tmp" "${backup}"
fi

echo "Starting services..."
MIGRATIONS_STARTED=true
compose up -d --remove-orphans --wait --wait-timeout 180

echo "Reloading Caddy..."
compose exec -T caddy caddy reload --config /etc/caddy/Caddyfile

echo "Checking the backend..."
compose exec -T backend /tradstry healthcheck

trap - ERR

echo "Removing images older than the previous release..."
if ! prune_old_images "${PREVIOUS_TAG}"; then
  echo "Warning: old image cleanup failed; the deployment itself succeeded." >&2
fi

echo "Deployed ${COMMIT_SHA} (${IMAGE_TAG})."
compose ps
