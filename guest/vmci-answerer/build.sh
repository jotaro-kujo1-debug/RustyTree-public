#!/bin/bash
# Build guest VMCI answerer (Windows exe via mingw) + Linux harness.
set -euo pipefail
cd "$(dirname "$0")"

echo "== Linux harness (portable core, fake registry) =="
gcc -O2 -Wall -Wextra -std=c11 -o test_harness test_harness.c seat_core.c clip_listener.c clip_source.c shell_agent.c
./test_harness

echo "== Windows guest exe (mingw cross-compile) =="
if command -v x86_64-w64-mingw32-gcc >/dev/null; then
    x86_64-w64-mingw32-gcc -O2 -Wall -Wextra -std=c11 \
        -o vmci-answerer.exe main_win.c reg_win.c win_list.c spawn_win.c event_win.c input_win.c file_win.c state_win.c seat_core.c clip_listener.c clip_source.c clip_source_win.c shell_agent.c shell_agent_win.c \
        -lws2_32 -ladvapi32 -luser32 -lgdi32 -lole32 -lshell32 -luuid -luserenv
    ls -l vmci-answerer.exe
    file vmci-answerer.exe
else
    echo "x86_64-w64-mingw32-gcc not found: Windows exe NOT compiled."
    echo "Install gcc-mingw-w64-x86-64, or compile main_win.c"
    echo "reg_win.c win_list.c spawn_win.c event_win.c input_win.c file_win.c state_win.c seat_core.c clip_listener.c clip_source.c clip_source_win.c shell_agent.c shell_agent_win.c with MSVC +"
    echo "ws2_32.lib advapi32.lib user32.lib gdi32.lib ole32.lib userenv.lib."
fi
