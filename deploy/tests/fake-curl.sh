#!/usr/bin/env bash
# A fake curl for deploy/tests/release-selftest.sh: records the call and succeeds.
echo "curl $*" >>"${FAKE_LOG:?FAKE_LOG is not set}"
exit 0
