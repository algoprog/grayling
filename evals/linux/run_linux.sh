#!/bin/bash
# Runs the Linux programs of evals/SPEC.md: ibus-typing-booster and Presage, each in a container of its own (Debian 13 trixie).
#   evals/linux/run_linux.sh [date] [limit] [system...]   # limit: the first N texts only (a trial, not copied to runs/); systems: presage, ibus-typing-booster (both)
# Nothing but GRAYLING_EVALS_WORK (default: <temp folder>/grayling-evals) and this folder is written.
# Containers are named gray-lin-*, run at nice 10 (one thread each) and are removed when they end (`docker rm -f NAME` stops one by name).
set -euo pipefail
cd "$(dirname "$0")/.."
EV=$PWD
DATE=${1:-$(date +%F)}
LIMIT=${2:-0}
WORK=${GRAYLING_EVALS_WORK:-${TMPDIR:-/tmp}/grayling-evals}
OUT=$WORK/linux/out
[ "${2:-0}" = 0 ] || OUT=$WORK/linux/trial
mkdir -p "$OUT"
IMG=gray-linux-eval
nice -n 10 docker build -q -t $IMG -f linux/Dockerfile linux >/dev/null
SYSTEMS=("${@:3}"); [ ${#SYSTEMS[@]} -gt 0 ] && [ -n "${SYSTEMS[0]}" ] || SYSTEMS=(presage ibus-typing-booster)
for sys in "${SYSTEMS[@]}"; do
  case $sys in
    presage) cmd="python3 /evals/linux/drive_presage.py" ;;
    ibus-typing-booster) cmd="dbus-run-session -- python3 /evals/linux/drive_itb.py" ;;
  esac
  docker rm -f gray-lin-$sys >/dev/null 2>&1 || true
  docker run --rm --name gray-lin-$sys --cpus 1 \
    -v "$EV":/evals:ro -v "$OUT":/out \
    $IMG bash -c "export HOME=/tmp/home LANG=C.UTF-8 GSETTINGS_BACKEND=memory PYTHONDONTWRITEBYTECODE=1 CUDA_VISIBLE_DEVICES=; mkdir -p \$HOME;
      nice -n 10 $cmd /evals/data/texts.jsonl /out $DATE $LIMIT 2>&1 | grep -v 'key.code\|Gdk\|audio' | tail -20; chown -R $(id -u):$(id -g) /out"
  if [ "$LIMIT" = 0 ]; then
    mkdir -p "$EV/runs/$sys"
    cp "$OUT/$sys/$DATE.jsonl" "$EV/runs/$sys/$DATE.jsonl"
  else
    echo "trial of $LIMIT texts: $OUT/$sys/$DATE.jsonl (not copied to runs/)"
  fi
done
