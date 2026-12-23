#!/bin/sh
set -eu
cd "$(dirname "$0")"
cc -O2 -Wall -Wextra -Werror -o /tmp/test_railmono rt_railmono.c
/tmp/test_railmono
