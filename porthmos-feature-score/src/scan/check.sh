export LC_ALL=C
S=
if [ "$(id -u)" != 0 ] && sudo -n true >/dev/null 2>&1; then S='sudo -n'; fi

echo 'porthmos:begin ports'
for f in /proc/net/tcp /proc/net/tcp6 /proc/net/udp /proc/net/udp6; do
  if [ -e "$f" ] && ! head -n 1 "$f" >/dev/null 2>&1; then echo unreadable; fi
done
echo 'porthmos:end ports'

echo 'porthmos:begin ssh'
sshd=$(command -v sshd || echo /usr/sbin/sshd)
if [ -x "$sshd" ] && ! "$sshd" -T 2>/dev/null && ! sudo -n "$sshd" -T 2>/dev/null; then
  [ "$(id -u)" = 0 ] || echo porthmos:no-access
fi
echo 'porthmos:end ssh'

echo 'porthmos:begin certificates'
$S sh -s <<'PORTHMOS_CERTIFICATES'
command -v openssl >/dev/null 2>&1 || { echo no-openssl; exit 0; }
# A path is shown, never run: anything that could forge a line or a column becomes '?'.
say() { printf '%s\t%s\n' "$1" "$(printf '%s' "$2" | tr -c '[:alnum:][:punct:] ' '?')"; }
check() {
  if ! openssl x509 -noout -in "$1" >/dev/null 2>&1; then say unread "$1"
  elif ! openssl x509 -noout -checkend 0 -in "$1" >/dev/null 2>&1; then say expired "$1"
  elif ! openssl x509 -noout -checkend 2592000 -in "$1" >/dev/null 2>&1; then say soon "$1"
  else say ok "$1"; fi
}
# Whether a folder that exists can be listed to the bottom; says so when it cannot.
open() {
  [ -e "$1" ] || { [ -L "$1" ] && say unread "$1"; return 1; }
  find -L "$1" -type d >/dev/null 2>&1 || { say unread "$1"; return 1; }
}
{
  # Without root a store can be hidden behind a folder that looks absent.
  [ "$(id -u)" = 0 ] || say unread 'some stores need root'
  if open /etc/letsencrypt/live; then
    for f in /etc/letsencrypt/live/*/cert.pem; do
      if [ -e "$f" ] || [ -L "$f" ]; then printf '%s\n' "$f"; fi
    done
  fi
  c=/var/lib/caddy/.local/share/caddy/certificates
  if open "$c"; then find "$c" -type f -name '*.crt'; fi
  for server in nginx apache2 httpd; do
    open "/etc/$server" || continue
    find -L "/etc/$server" \( -name sites-available -o -name mods-available -o -name conf-available -o -name logs -o -name modules \) -prune -o -type f -print |
    while IFS= read -r conf; do
      if [ ! -r "$conf" ]; then say unread "$conf"; continue; fi
      sed -n 's/^[[:space:]]*\(ssl_certificate\|SSLCertificateFile\)[[:space:]][[:space:]]*"\{0,1\}\([^";#[:space:]]*\).*/\2/p' "$conf"
    done
  done
} | sort -u | {
  n=0
  tab=$(printf '\t')
  while IFS= read -r f; do
    case $f in
      "unread$tab"*) printf '%s\n' "$f"; continue ;;
    esac
    n=$((n + 1))
    if [ "$n" -gt 200 ]; then say unread 'more than 200 certificates'; break; fi
    case $f in
      /*'$'*) say unread "$f" ;;
      /*) check "$f" ;;
      # Relative and variable paths are resolved by the web server; they are not guessed.
      *) say unread "$f" ;;
    esac
  done
}
PORTHMOS_CERTIFICATES
echo 'porthmos:end certificates'
