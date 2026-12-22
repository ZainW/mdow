#!/bin/sh
# `blood test` with what the test programs need to link and start (see tools/cc):
#   tools/test.sh app
#   tools/test.sh data --seeds 0:300
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$here"
MDOW_RPATH="$here/pkg/ui/linux/third_party/wgpu/lib" BLOOD_CC="$here/tools/cc" exec blood test "$@"
