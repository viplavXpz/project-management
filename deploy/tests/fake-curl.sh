#!/usr/bin/env bash
# A fake curl for deploy/tests/release-selftest.sh: records the call and succeeds (FAKE_FAIL_CURL set: exits 22).
echo "curl $*" >>"${FAKE_LOG:?FAKE_LOG is not set}"
[[ -z "${FAKE_FAIL_CURL:-}" ]] || { echo "fake curl: failing on demand" >&2; exit 22; }
exit 0
