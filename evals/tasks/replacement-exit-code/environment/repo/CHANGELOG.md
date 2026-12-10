# Changelog

## Unreleased

- New configuration parser: each format version declares its keys, so a misspelt key is
  reported (exit 2) instead of silently ignored.

## 1.0.0

- Configuration format version 2 with named counters. Version 1 files, including those
  without `formatVersion`, are still read.
