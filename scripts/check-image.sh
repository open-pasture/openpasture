#!/usr/bin/env bash
# Start an openpasture image on an empty farm and wait until it is healthy.
#   scripts/check-image.sh <image>
set -euo pipefail
image=${1:?usage: scripts/check-image.sh <image>}
id=$(docker run -d "$image")
trap 'docker rm -fv "$id" > /dev/null' EXIT
for _ in $(seq 60); do
  if docker exec "$id" openpasture health; then echo "$image is healthy"; exit 0; fi
  [ "$(docker inspect -f '{{.State.Running}}' "$id")" = true ] || break
  sleep 2
done
docker logs --tail 100 "$id" >&2
echo "::error::$image did not become healthy"
exit 1
