#!/bin/sh
# Tauri's --runner expects a cargo-compatible command. This wrapper forwards
# cargo arguments to cargo-xwin so the Windows MSVC target can be cross-built
# from macOS/Linux.
if [ -d "/opt/homebrew/opt/llvm/bin" ]; then
  export PATH="/opt/homebrew/opt/llvm/bin:$PATH"
fi
if [ -d "/usr/local/opt/llvm/bin" ]; then
  export PATH="/usr/local/opt/llvm/bin:$PATH"
fi
if [ -d "/opt/homebrew/opt/lld/bin" ]; then
  export PATH="/opt/homebrew/opt/lld/bin:$PATH"
fi
exec cargo xwin "$@"
