#!/bin/sh
# Prints the run code of this run: the GitHub run id (or a UTC time and the pid), and the attempt.
# The only place that builds the code: pre-push exports it, and test-gate.sh uses it when RUN is unset.
printf '%s\n' "${GITHUB_RUN_ID:-$(date -u +%Y%m%dT%H%M%SZ)-$$}-${GITHUB_RUN_ATTEMPT:-1}"
