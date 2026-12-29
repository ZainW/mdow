#!/bin/sh
# Fetches the packages in package.lock. Once per worktree.
set -eu
cd "$(dirname "$0")/.."
exec blood pkg fetch
