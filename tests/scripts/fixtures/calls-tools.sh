#!/usr/bin/env bash
set -e
pwd
docker compose -f "/var/lib/postgresql" ps
curl -s "http://x/a b"
7z t archive
exit 4
