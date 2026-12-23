#!/bin/sh
# The stand-in of ssh for the tests of this crate, as test/fixtures/fake-ssh.js is for those of the JavaScript. Its
# settings are the variables KSPROXY_FAKE_* below.
# The file `ask` beside it holds the questions of a -M, one after the other: password kbdint kbdint84 hostkey code jump
# hang. It is a file, as the ssh of a saved password gets the environment that the helper was made with.
#   LOG       a file: each call adds a line, its words each followed by |
#   ENV       a file: a -M writes its environment there
#   SAY       a -M writes this text on standard error first; LATE: the process that stays writes it after 300 ms
#   FAIL      a -M of this host ends with 255
#   PASSWORD  the right password; ASKLOG: a file, a line "PID right|wrong PROMPT" for each password question
#   PROCESS   a -M leaves a process whose command line holds ControlPath=SOCKET, and the socket file holds its pid
#   PIDLOG    a file: the pid of a -M or a check of init that waits
#   NOSTAY    a -M makes no socket; DROP: it removes it again after 900 ms and ends with 255; BEFORE: seconds before it
#   DEAF      -O exit fails and ends nothing
#   HANG      -O exit never ends; EXITWAIT: a file, -O exit waits while it is there
#   MUTE      -O check never answers
#   UNWELL    -O check fails, though the connection is there
#   CHECKING  a file that -O check makes; it then takes 0.6 s
#   FAILING   a file: a -M fails while it is there; MASTERWAIT: a file, a -M waits while it is there
#   HELD      a file: -O check writes `held` into it and waits while it is there; CHECKONCE: a file, the check that finds
#             it removes it and fails
#   STREAM    the script of a stream (-W) and of a run in place of this; PORT: where the relay of it connects to
#   REPLY     the script that the check of init runs in place of its shell; SHELL: init and calls run in /bin/sh
say() { printf '%s\n' "$1" >&2; }
[ -z "$KSPROXY_FAKE_LOG" ] || { printf '%s|' "$@"; echo; } >> "$KSPROXY_FAKE_LOG"

last= op= socket= before= batch= master=
for word in "$@"; do
  case "$before" in
    -O) op=$word ;;
    -S) socket=$word ;;
    -o)
      case "$word" in
        ControlPath=*) socket=${word#ControlPath=} ;;
        BatchMode=*) batch=${batch:-$word} ;;
      esac ;;
  esac
  [ "$word" = -M ] && master=1
  before=$word last=$word
done

# The answer of SSH_ASKPASS to one question, as ssh reads it. The program must be a child of this very process.
ask() {
  answer=
  [ "$SSH_ASKPASS_REQUIRE" = force ] || return
  "$SSH_ASKPASS" "$1" > "$socket.answer" 2>/dev/null && answer=$(cat "$socket.answer")
  rm -f "$socket.answer"
}
login() {
  [ -n "$logged" ] && return
  password=1
  [ "$batch" = BatchMode=yes ] && return
  ask "$1"
  right=wrong
  [ "$answer" = "$KSPROXY_FAKE_PASSWORD" ] && right=right logged=1
  [ -z "$KSPROXY_FAKE_ASKLOG" ] || printf '%s %s %s\n' "$$" "$right" "$1" >> "$KSPROXY_FAKE_ASKLOG"
}
waits() { [ -z "$KSPROXY_FAKE_PIDLOG" ] || echo "$$" >> "$KSPROXY_FAKE_PIDLOG"; }

if [ "$1" = -l ]; then # the ssh of a jump
  socket=$KSPROXY_FAKE_JUMP
  ask "alice@jump1's password: "
  [ "$answer" = 'jump horse 7' ] && exit 0
  exit 255
elif [ -n "$master" ]; then
  [ -z "$KSPROXY_FAKE_ENV" ] || env > "$KSPROXY_FAKE_ENV"
  [ -z "$KSPROXY_FAKE_SAY" ] || printf '%b' "$KSPROXY_FAKE_SAY" >&2
  [ "$KSPROXY_FAKE_FAIL" = "$last" ] && exit 255
  [ -e "$KSPROXY_FAKE_FAILING" ] && exit 255
  [ ! -e "$KSPROXY_FAKE_MASTERWAIT" ] || waits
  while [ -e "$KSPROXY_FAKE_MASTERWAIT" ]; do sleep 0.02; done
  logged= password=
  for step in $(cat "${0%/*}/ask" 2>/dev/null); do
    case "$step" in
      password) login "alice@$last's password: " ;;
      kbdint) login "(alice@$last) Password: " ;;
      kbdint84) login 'Password: ' ;;
      hostkey)
        [ "$batch" = BatchMode=yes ] && answer= || ask "The authenticity of host '$last' can't be established.
Are you sure you want to continue connecting (yes/no/[fingerprint])? "
        [ "$answer" = yes ] || { say 'Host key verification failed.'; exit 255; } ;;
      code)
        ask "(alice@$last) Verification code: "
        [ "$answer" = 1234 ] || exit 255 ;;
      jump) KSPROXY_FAKE_JUMP=$socket.jump "$0" -l alice -p 2222 -W "[$last]:2222" jump1 || exit 255 ;;
      hang)
        trap '' TERM
        waits
        while :; do sleep 0.1; done ;;
    esac
  done
  [ -n "$password" ] && [ -z "$logged" ] && { say 'Permission denied'; exit 255; }
  [ -z "$KSPROXY_FAKE_BEFORE" ] || sleep "$KSPROXY_FAKE_BEFORE"
  [ -z "$KSPROXY_FAKE_NOSTAY" ] || exit 0
  [ -z "$KSPROXY_FAKE_LATE" ] || { sleep 0.3; printf '%b' "$KSPROXY_FAKE_LATE" >&2; } </dev/null >/dev/null &
  if [ -n "$KSPROXY_FAKE_PROCESS" ]; then
    /bin/sh -c "$KSPROXY_FAKE_PROCESS" "ControlPath=$socket" </dev/null >/dev/null 2>&1 &
    printf %s "$!" > "$socket"
  else
    : > "$socket"
  fi
  if [ -n "$KSPROXY_FAKE_DROP" ]; then
    sleep 0.9
    rm -f "$socket"
    exit 255
  fi
  exit 0
elif [ "$op" = check ]; then
  [ -z "$KSPROXY_FAKE_MUTE" ] || exec sleep 60
  [ -z "$KSPROXY_FAKE_CHECKING" ] || { : > "$KSPROXY_FAKE_CHECKING"; sleep 0.6; }
  if [ -e "$KSPROXY_FAKE_CHECKONCE" ]; then
    rm -f "$KSPROXY_FAKE_CHECKONCE"
    exit 255
  fi
  if [ -e "$KSPROXY_FAKE_HELD" ]; then
    there=
    [ -e "$socket" ] && there=1
    [ "$(cat "$KSPROXY_FAKE_HELD")" = hold ] && printf held > "$KSPROXY_FAKE_HELD" &&
      while [ -e "$KSPROXY_FAKE_HELD" ]; do sleep 0.02; done
    [ -n "$there" ] || exit 255
  fi
  [ -e "$socket" ] || exit 255
  [ -z "$KSPROXY_FAKE_UNWELL" ] || { printf 'Master running (pid=%s)\r\n' "$(cat "$socket")" >&2; exit 1; }
  pid=$(cat "$socket")
  [ -z "$pid" ] || printf 'Master running (pid=%s)\r\n' "$pid" >&2
  exit 0
elif [ "$op" = exit ]; then
  [ -z "$KSPROXY_FAKE_DEAF" ] || exit 255
  while [ -n "$KSPROXY_FAKE_HANG" ] || [ -e "$KSPROXY_FAKE_EXITWAIT" ]; do sleep 0.02; done
  [ -s "$socket" ] && kill "$(cat "$socket")" 2>/dev/null
  rm -f "$socket"
  exit 0
elif [ -n "$KSPROXY_FAKE_STREAM" ]; then
  waits
  [ -e "$socket" ] || { say "Control socket connect($socket): No such file or directory"; exit 255; }
  eval "$KSPROXY_FAKE_STREAM"
  exit
elif [ -n "$KSPROXY_FAKE_SHELL" ]; then
  exec /bin/sh -c "$last"
elif [ "$1 $2" = '-F /dev/null' ]; then
  input=$(cat)
  [ -z "$KSPROXY_FAKE_LOG" ] || printf 'input %s\n' "$input" >> "$KSPROXY_FAKE_LOG"
  [ -e "$socket" ] || { say "Control socket connect($socket): No such file or directory"; exit 255; }
  [ -z "$KSPROXY_FAKE_REPLY" ] || { waits; eval "$KSPROXY_FAKE_REPLY"; exit; }
  case "$input" in *'echo ksproxy-init-ok') echo ksproxy-init-ok ;; esac
  exit 0
fi
exit 64
