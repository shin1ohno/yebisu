#!/bin/bash
# A small script to edit.
name="${1:-world}"
for i in 1 2 3; do
  echo "hello, $name ($i)"
done
