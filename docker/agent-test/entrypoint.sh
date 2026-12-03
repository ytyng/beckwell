#!/bin/sh
set -eu
if [ -z "${AUTHORIZED_KEY:-}" ]; then
  echo "AUTHORIZED_KEY is not set" >&2
  exit 1
fi
install -d -m 700 -o agent -g agent /home/agent/.ssh
printf '%s\n' "$AUTHORIZED_KEY" > /home/agent/.ssh/authorized_keys
chown agent:agent /home/agent/.ssh/authorized_keys
chmod 600 /home/agent/.ssh/authorized_keys
# Host keys are made per container so none is baked into the image.
ssh-keygen -A >/dev/null
exec /usr/sbin/sshd -D -e
