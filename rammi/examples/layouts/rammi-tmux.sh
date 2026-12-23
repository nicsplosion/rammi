#!/bin/sh
# A tmux session "rammi" with the clock and the weather side by side and the now-playing
# box under them. Attaches if it exists. Needs timi, vedr and omr on PATH.
set -e
if ! tmux has-session -t rammi 2>/dev/null; then
  tmux new-session -d -s rammi -x 130 -y 22 timi
  tmux split-window -t rammi -h -l 75 vedr
  tmux split-window -t rammi:0.0 -v -l 7 omr
  tmux select-pane -t rammi:0.0
fi
exec tmux attach -t rammi
