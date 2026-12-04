#!/bin/bash
# PreToolUse hook on Bash: refuse pkill and killall. BSD pkill stops reading options at its first
# pattern, so `pkill -f cat -U 501 -x` once matched "cat" in "/Applications" and quit every app.
# Stop only what you started, by the PID you recorded ($!): kill "$pid".
if jq -r '.tool_input.command // ""' | grep -qE '(^|[^[:alnum:]_-])(pkill|killall)([^[:alnum:]_-]|$)'; then
  echo "Blocked: never pkill or killall by name or pattern. Record \$! when you start a process and kill that PID." >&2
  exit 2
fi
exit 0
