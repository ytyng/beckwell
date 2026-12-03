# Keys are written here by up.sh after the container starts, so they never land in the image or on the host's disk.
if [ -f "$HOME/.agent-env" ]; then
  set -a
  . "$HOME/.agent-env"
  set +a
fi
