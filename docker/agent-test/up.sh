#!/bin/sh
# Starts the agent test container and puts the API keys from 1Password into it.
# The keys go from `op read` into the container through a pipe; nothing is written on the host.
set -eu
cd "$(dirname "$0")"

OP_ENV_REF="${OP_ENV_REF:-op://development/beckwell-agent-test/.env}"
PORT="${AGENT_TEST_SSH_PORT:-2222}"
KEY="$PWD/~id_ed25519"
KNOWN_HOSTS="$PWD/~known_hosts"
SSH_CONFIG="$PWD/~ssh_config"

[ -f "$KEY" ] || ssh-keygen -q -t ed25519 -N '' -C beckwell-agent-test -f "$KEY"

# Read first so a failed 1Password sign-in stops here instead of leaving a container without keys.
# Tracing (sh -x) would print the keys.
{ set +x; } 2>/dev/null
AGENT_ENV="$(op read "$OP_ENV_REF")"

AUTHORIZED_KEY="$(cat "$KEY.pub")"
AGENT_TEST_SSH_PORT="$PORT"
export AUTHORIZED_KEY AGENT_TEST_SSH_PORT
docker compose up -d --build
# Each container makes its own host keys, so trust exactly the ones it made.
i=0
until docker compose exec -T agent test -f /etc/ssh/ssh_host_ed25519_key.pub; do
  i=$((i + 1)); [ "$i" -lt 30 ] || { echo "sshd did not create its host key" >&2; exit 1; }
  sleep 1
done
HOST_KEY="$(docker compose exec -T agent cat /etc/ssh/ssh_host_ed25519_key.pub)"
printf '[127.0.0.1]:%s %s\n' "$PORT" "$(printf '%s' "$HOST_KEY" | cut -d' ' -f1-2)" > "$KNOWN_HOSTS"

printf '%s\n' "$AGENT_ENV" | docker compose exec -T -u agent agent sh -c 'umask 077; cat > "$HOME/.agent-env"'

cat > "$SSH_CONFIG" <<CONFIG
Host beckwell-agent-test
  HostName 127.0.0.1
  Port $PORT
  User agent
  IdentityFile "$KEY"
  IdentitiesOnly yes
  UserKnownHostsFile "$KNOWN_HOSTS"
  StrictHostKeyChecking yes
  HostKeyAlgorithms ssh-ed25519
CONFIG

echo "Ready. Try: ssh -F '$SSH_CONFIG' beckwell-agent-test 'pi --version; opencode --version'"
