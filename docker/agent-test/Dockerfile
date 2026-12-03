FROM node:22-bookworm-slim

ARG OPENCODE_VERSION=1.19.6
ARG PI_VERSION=1.6.1

RUN apt-get update \
 && apt-get install -y --no-install-recommends openssh-server git ripgrep ca-certificates procps \
 && rm -rf /var/lib/apt/lists/* \
 && rm -f /etc/ssh/ssh_host_*_key /etc/ssh/ssh_host_*_key.pub \
 && mkdir -p /run/sshd \
 && sed -i 's/^AcceptEnv/#AcceptEnv/' /etc/ssh/sshd_config \
 && npm install -g "opencode-ai@${OPENCODE_VERSION}" "@earendil-works/pi-coding-agent@${PI_VERSION}" \
 && npm cache clean --force

RUN useradd -m -s /bin/bash agent \
 && mkdir -p /workspace && chown agent:agent /workspace

COPY sshd_config /etc/ssh/sshd_config.d/agent-test.conf
COPY profile.sh /home/agent/.profile
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chown agent:agent /home/agent/.profile && chmod 755 /usr/local/bin/entrypoint.sh

WORKDIR /workspace
EXPOSE 22
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
