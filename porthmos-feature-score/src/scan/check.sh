export LC_ALL=C
S=
if [ "$(id -u)" != 0 ] && sudo -n true >/dev/null 2>&1; then S='sudo -n'; fi

echo 'porthmos:begin ports'
for f in /proc/net/tcp /proc/net/tcp6 /proc/net/udp /proc/net/udp6; do
  if [ -e "$f" ] && ! head -n 1 "$f" >/dev/null 2>&1; then echo unreadable; fi
done
echo 'porthmos:end ports'

