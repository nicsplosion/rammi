#!/bin/sh
# A tmux session "notes" with the notes beside the to-do list. Attaches if it exists.
# Needs blad and verk on PATH.
set -e
if ! tmux has-session -t notes 2>/dev/null; then
  tmux new-session -d -s notes -x 110 -y 30 blad
  tmux split-window -t notes -h -l 46 verk
  tmux select-pane -t notes:0.0
fi
exec tmux attach -t notes
