#!/bin/sh
set -eu
cd "$(dirname "$0")"
AUTHORIZED_KEY=unused docker compose down
