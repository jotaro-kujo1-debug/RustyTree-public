#!/bin/sh
set -e
cd "$(dirname "$0")"
cc -std=c11 -Wall -Wextra -Werror -O2 -o /tmp/test_raillayer rail_layer.c
/tmp/test_raillayer
