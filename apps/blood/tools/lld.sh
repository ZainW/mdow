# Blood looks for ld.lld on PATH. Rustup ships one even on systems without a separate lld.
if ! command -v ld.lld >/dev/null 2>&1; then
  for dir in "${RUSTUP_HOME:-$HOME/.rustup}"/toolchains/*/lib/rustlib/*/bin/gcc-ld; do
    if [ -x "$dir/ld.lld" ]; then
      export PATH="$PATH:$dir"
      break
    fi
  done
fi
