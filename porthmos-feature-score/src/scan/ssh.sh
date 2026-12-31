echo 'porthmos:begin ssh'
sshd=$(command -v sshd || echo /usr/sbin/sshd)
if [ -x "$sshd" ] && ! "$sshd" -T 2>/dev/null && ! sudo -n "$sshd" -T 2>/dev/null; then
  [ "$(id -u)" = 0 ] || echo porthmos:no-access
fi
echo 'porthmos:end ssh'

