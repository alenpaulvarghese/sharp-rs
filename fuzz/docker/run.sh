#!/bin/sh
# Builds and runs one fuzz target on Linux arm64 in Docker.
#
#   fuzz/docker/run.sh <target> <seconds> [address|none] [extra libFuzzer args...]
#
# The repository is mounted read-only. The build (target dir) and everything the run
# writes (corpus, artifacts, logs) go to the Docker volume `sharp-rs-fuzz-scratch`,
# under /scratch/<target>/. To inspect findings: docker run --rm -v sharp-rs-fuzz-scratch:/scratch alpine ls /scratch
set -eu
target=${1:?target: pipeline_ops, decode_bytes or svg_input}
seconds=${2:?seconds}
sanitizer=${3:-address}
if [ $# -ge 3 ]; then shift 3; else shift $#; fi
repo=$(cd "$(dirname "$0")/../.." && pwd)

docker build --platform linux/arm64 -t sharp-rs-fuzz "$repo/fuzz/docker" >&2

exec docker run --rm --platform linux/arm64 --cpus "${FUZZ_CPUS:-2}" \
  -v "$repo":/src:ro -v sharp-rs-fuzz-scratch:/scratch \
  -e CARGO_TARGET_DIR=/scratch/target -e FUZZ_TARGET="$target" -e FUZZ_SECONDS="$seconds" \
  -e FUZZ_SANITIZER="$sanitizer" -e FUZZ_STRICT="${FUZZ_STRICT:-}" \
  sharp-rs-fuzz sh -c '
    set -eu
    cd /src/fuzz
    cargo +nightly fuzz build --sanitizer "$FUZZ_SANITIZER" "$FUZZ_TARGET"
    bin=$(ls -d /scratch/target/*/release/"$FUZZ_TARGET")
    out=/scratch/$FUZZ_TARGET-$FUZZ_SANITIZER
    mkdir -p "$out/corpus" "$out/artifacts"
    # libFuzzer saves new inputs to the first directory, which must be the writable one.
    case "$FUZZ_TARGET" in
      pipeline_ops) args="-max_len=512 $out/corpus" ;;
      decode_bytes) args="-max_len=262144 $out/corpus /src/fuzz/seeds" ;;
      svg_input)    args="-max_len=4096 -dict=/src/fuzz/svg.dict $out/corpus /src/fuzz/seeds" ;;
    esac
    [ -z "$FUZZ_STRICT" ] && unset FUZZ_STRICT
    cd "$out"
    exec "$bin" -max_total_time="$FUZZ_SECONDS" -rss_limit_mb=2048 -timeout=30 -print_final_stats=1 \
      -artifact_prefix="$out/artifacts/" '"$*"' $args
  '
