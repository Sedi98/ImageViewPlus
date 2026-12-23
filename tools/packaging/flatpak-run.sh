#!/bin/sh
# Deleted pictures belong in the user's own trash, not in one private to the sandbox.
export XDG_DATA_HOME="${HOST_XDG_DATA_HOME:-$HOME/.local/share}"
exec /app/bin/imageviewplus.bin "$@"
