#!/bin/sh
# For checks in lbo-loop's sandbox. Without a name, or with -t, macOS's mktemp uses the folder of the whole account, which
# is closed there, and not TMPDIR.
options="" prefix=tmp named=""
for word do
  case $named$word in
    t*) prefix=$word; named=""; continue ;;
    -t) named=t; continue ;;
    -t*) prefix=${word#-t}; continue ;;
    -[dqu]|-[dqu][dqu]) options="$options $word"; continue ;;
    -dt|-qt|-ut) options="$options ${word%t}"; named=t; continue ;;
  esac
  exec /usr/bin/mktemp "$@"
done
# shellcheck disable=SC2086
exec /usr/bin/mktemp $options "${TMPDIR%/}/$prefix.XXXXXXXXXX"
