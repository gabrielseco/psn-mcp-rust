#!/bin/sh
# Starts as root only to hand the mounted volume to the app's user.
# Migrations run here because Fly doesn't mount volumes on release machines.
set -eu
chown -R nobody:nogroup /app/storage
exec setpriv --reuid=nobody --regid=nogroup --clear-groups \
    sh -c './psn-mcp migrate --force && exec ./psn-mcp serve'
