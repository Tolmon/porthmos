# A plain Debian server: sshd, a user with passwordless sudo, and no package lists.
FROM debian:13-slim
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends openssh-server sudo \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /run/sshd \
    && useradd --create-home --shell /bin/sh porthmos \
    && echo 'porthmos ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/porthmos
# Ends by itself, so that an interrupted run leaves nothing behind for long.
CMD ["timeout", "1800", "/usr/sbin/sshd", "-D", "-e"]
