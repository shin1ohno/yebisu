#!/bin/sh
# vim with the cure of vm/vimwait.c.
LD_PRELOAD=/usr/lib/vimwait.so exec /usr/bin/vim "$@"
