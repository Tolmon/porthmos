# Finds scheduled restic and borg jobs. Command lines can hold repository passwords: they are read here and never
# printed. The only output is fixed words: `job TOOL KIND`, `unread WHY` and a last `done`. `R` is empty on a
# server; the tests point it at a sample tree.
R=${R-}

# Reads cron, unit or script lines. Prints `job TOOL KIND`, and `path /file` for scripts that may hold the job.
PROG='
function base(word) { sub(/.*\//, "", word); sub(/:.*/, "", word); return word }
# The first word after the tool that is one of its subcommands decides; options and their values are skipped.
function backs_up(tool, t, i, n,    j, w, other) {
  for (j = i + 1; j <= n; j++) {
    w = t[j]
    if (tool == "restic") { if (w ~ /^(backup|forget|prune|check|restore|snapshots|init|unlock|stats|copy|mount|ls|cat|find|key|list|diff|dump|tag|self-update|version)$/) return w == "backup" }
    else if (tool == "borg") { if (w ~ /^(create|prune|check|list|info|init|compact|extract|mount|delete|rename|export-tar|key|break-lock)$/) return w == "create" }
    else if (tool == "emborg") { if (w == "create") return 1 }
    else if (tool == "autorestic") { if (w == "backup" || w == "cron") return 1 }
    else if (tool == "resticprofile") { if (w ~ /(^|\.)backup(@|$)/) return 1 }
    else {
      if (w == "create") return 1
      if (w ~ /^(check|list|info|rlist|restore|extract|mount|umount|prune|compact|config|init|rcreate|repo-create|export-tar|borg|--version|--help)$/) other = 1
    }
  }
  return tool == "borgmatic" && !other
}
function command(line,    s, ns, seg, n, t, i, w) {
  ns = split(line, seg, /[;|&]+/)
  for (s = 1; s <= ns; s++) {
    n = split(seg[s], t, "[ \t()<>\"\047`=]+")
    for (i = 1; i <= n; i++) {
      w = base(t[i])
      # These name a tool without running it.
      if (w ~ /^(echo|printf|logger|which|command|type|test|\[|apt|apt-get|dnf|yum|pip|pipx|find|rm|cat|tail|grep|ls|mkdir|chown|chmod|logrotate|cd|mv|cp|source|systemctl|journalctl|pgrep|pkill)$/) break
      if (w ~ /^(restic|borg|borgmatic|resticprofile|autorestic|emborg)$/) {
        if (backs_up(w, t, i, n)) print "job\t" w "\t" kind
      } else if (mode != "script" && t[i] ~ /^\//) print "path\t" t[i]
    }
  }
}
{
  if (sub(/\\$/, "")) { held = held $0 " "; next }
  line = held $0; held = ""
  sub(/^[ \t]+/, "", line)
  if (line ~ /^#/) next
  if (mode == "cron" && line !~ /^[0-9*@]/) next
  if (mode == "unit") { if (line !~ /^ExecStart[ \t]*=/) next; sub(/^ExecStart[ \t]*=[ \t]*[-@:+!]*/, "", line); gsub(/%h/, home, line) }
  command(line)
}'

unread() { printf 'unread\t%s\n' "$1"; }
# Whether a folder is there and can be listed; says so when it is there and cannot.
open() {
  [ -d "$1" ] || return 1
  ls "$1" >/dev/null 2>&1 || { unread file; return 1; }
}
# read_job MODE KIND FILE: reads one file, then one level of the scripts it runs.
read_job() {
  [ -f "$3" ] || return 0
  [ -r "$3" ] || { unread file; return 0; }
  found=$(awk -v mode="$1" -v kind="$2" -v home="$home" "$PROG" "$3" 2>/dev/null) || unread file
  printf '%s\n' "$found" | while IFS="$tab" read -r what value rest; do
    case $what in
      job) printf 'job\t%s\t%s\n' "$value" "$rest" ;;
      path)
        script=$R$value
        [ "$1" != script ] && [ -f "$script" ] || continue
        [ -r "$script" ] || { unread file; continue; }
        first=
        IFS= read -r first 2>/dev/null <"$script"
        case $first in '#!'*) read_job script "$2" "$script" ;; esac ;;
    esac
  done
}
# The first of the unit folders that has the file.
unit_file() {
  for d in $dirs; do
    if [ -e "$d/$1" ] || [ -L "$d/$1" ]; then printf '%s\n' "$d/$1"; return 0; fi
  done
  return 1
}
# timers KIND WANTS_ROOT...: the enabled timers, and what their services run. `dirs` holds the unit folders.
timers() {
  kind=$1
  shift
  for root in "$@"; do
    open "$root" || continue
    for folder in "$root"/*.wants "$root"/*.requires; do
      open "$folder" || continue
      for link in "$folder"/*.timer; do
        [ -e "$link" ] || [ -L "$link" ] || continue
        name=${link##*/}
        timer=$(unit_file "$name") || case $name in
          *@*) timer=$(unit_file "${name%%@*}@.timer") || timer=$link ;;
          *) timer=$link ;;
        esac
        service=
        if [ -r "$timer" ]; then service=$(sed -n 's/^Unit[[:space:]]*=[[:space:]]*//p' "$timer" | tail -n 1)
        elif [ -e "$timer" ]; then unread file; fi
        [ -n "$service" ] || service=${name%.timer}.service
        case $service in */*) continue ;; esac
        template=$service
        case $service in *@*) template=${service%%@*}@.service ;; esac
        file=$(unit_file "$service") || file=$(unit_file "$template") || continue
        read_job unit "$kind" "$file"
        for d in $dirs; do
          for one in "$service" "$template"; do
            open "$d/$one.d" || continue
            for extra in "$d/$one.d"/*.conf; do read_job unit "$kind" "$extra"; done
          done
        done
      done
    done
  done
}

jobs() {
  command -v awk >/dev/null 2>&1 || { unread file; return; }
  [ "$(id -u)" = 0 ] || unread root
  tab=$(printf '\t')
  home=

  for f in "$R/etc/crontab" "$R/etc/anacrontab"; do read_job cron system-cron "$f"; done
  if open "$R/etc/cron.d"; then
    for f in "$R"/etc/cron.d/*; do
      case $f in *.dpkg-*|*.disabled|*.bak|*~) continue ;; esac
      read_job cron system-cron "$f"
    done
  fi
  for period in hourly daily weekly monthly; do
    open "$R/etc/cron.$period" || continue
    for f in "$R/etc/cron.$period"/*; do
      case $f in *.dpkg-*|*.disabled|*.bak|*~) continue ;; esac
      if [ -x "$f" ]; then read_job script system-cron "$f"; fi
    done
  done
  for spool in /var/spool/cron/crontabs /var/spool/cron /var/spool/cron/tabs /etc/crontabs; do
    open "$R$spool" || continue
    for f in "$R$spool"/*; do read_job cron user-cron "$f"; done
  done

  system="$R/etc/systemd/system $R/usr/local/lib/systemd/system $R/usr/lib/systemd/system $R/lib/systemd/system"
  dirs=$system
  timers system-timer $system

  everyone="$R/etc/systemd/user $R/usr/local/lib/systemd/user $R/usr/lib/systemd/user"
  dirs=$everyone
  timers user-timer $everyone
  if [ -z "$R" ] && command -v getent >/dev/null 2>&1; then accounts=$(getent passwd); else accounts=$(cat "$R/etc/passwd" 2>/dev/null); fi
  [ -n "$accounts" ] || unread file
  homes=$(printf '%s\n' "$accounts" | cut -d: -f6 | sort -u)
  while IFS= read -r home; do
    case $home in ''|/) continue ;; /*) ;; *) continue ;; esac
    [ -d "$R$home" ] || continue
    [ -x "$R$home" ] || { unread file; continue; }
    # `dirs` is split at spaces, so a home with a space in its path cannot be searched.
    case $home in *[[:space:]]*) unread file; continue ;; esac
    own=$R$home/.config/systemd/user
    [ -d "$R$home/.config" ] || continue
    dirs="$own $everyone $R$home/.local/share/systemd/user"
    timers user-timer "$own"
  done <<HOMES
$homes
HOMES
}

jobs | sort -u
echo done
