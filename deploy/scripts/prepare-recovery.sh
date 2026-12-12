#!/usr/bin/env bash
# Build the reviewed previous source with the candidate's complete migration set.
set -Eeuo pipefail
base="$(cat deploy/recovery-base)"
candidate="$(git rev-parse HEAD)"
destination="${1:?usage: prepare-recovery.sh empty-directory}"
[[ "${base}" =~ ^[0-9a-f]{40}$ ]]
git cat-file -e "${base}^{commit}"
git merge-base --is-ancestor "${base}" "${candidate}"
mkdir -p "${destination}"
if [[ -n "$(ls -A "${destination}")" ]]; then
  echo "Recovery directory must be empty." >&2
  exit 1
fi
git archive "${base}" Dockerfile .dockerignore backend | tar -xf - -C "${destination}"
# Changed or removed historical migrations cannot use this additive recovery path.
while IFS= read -r old; do
  cmp "${destination}/${old}" "${old}"
done < <(git ls-tree -r --name-only "${base}" backend/migrations)
cp backend/migrations/*.sql "${destination}/backend/migrations/"
# The legacy MCP contract must not return during recovery.
grep -Fq 'let mcp = match config.stytch.issuer.clone() {' "${destination}/backend/src/main.rs"
sed 's/let mcp = match config.stytch.issuer.clone() {/let mcp = match None::<String> {/' \
  "${destination}/backend/src/main.rs" > "${destination}/backend/src/main.rs.tmp"
mv "${destination}/backend/src/main.rs.tmp" "${destination}/backend/src/main.rs"
