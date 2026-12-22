#!/usr/bin/env bash
# Runs the Rattle compiler on core/, inside a Linux container with no network.
#
#   tools/rattle.sh check    compile without proofs
#   tools/rattle.sh prove    prove memory safety and the contracts, then build at O3
#   tools/rattle.sh run      run the proved program, which runs the engine's checks
#
# The compiler lives in a Docker volume. velofy/recuva's tools/setup-rattle.sh fills it.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
image=${RATTLE_IMAGE:-recuva-rattle-base}
volume=${RATTLE_VOLUME:-recuva-rattle}
home=/opt/rattle/rattle-x86_64-linux
mkdir -p "$root/core/build"
inside() {
  docker run --rm --network none --platform linux/amd64 -v "$volume":/opt/rattle:ro -v "$root/core":/w -w /w \
    -e RATTLE_HOME=$home -e XDG_CACHE_HOME=/tmp/cache "$image" bash -c "export PATH=$home/bin:\$PATH; $1"
}
case ${1:-check} in
  check) inside "rattle-run --build-only --name recoon-core -o build/recoon-core-unproved /w" ;;
  prove) inside "time rattle-run --proved --release --build-only --name recoon-core -o build/recoon-core /w" ;;
  run) inside "build/recoon-core" ;;
  *) sed -n '2,8p' "$0"; exit 2 ;;
esac
