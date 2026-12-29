#!/bin/sh
# Give Blood the same linker as the tests, including safe identical code folding in release.
set -eu
cd "$(dirname "$0")/.."
. ./tools/lld.sh
exec blood build mdow.main "$@"
