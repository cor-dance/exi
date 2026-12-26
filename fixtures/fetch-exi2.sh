#!/bin/sh
# Downloads EXI2 / W3C EXI test suite data from exi-ng/exi2-testsuite into
# fixtures/exi2 (or EXI2_DIR) for tests/exi2.rs. Re-run to update as upstream grows.
#
# Environment overrides:
#   EXI2_REPO       git URL or local path (default: https://github.com/exi-ng/exi2-testsuite)
#   EXI2_REF        branch, tag, or commit (default: master)
#   EXI2_DIR        destination directory (default: fixtures/exi2)
#   EXI2_FETCH_ALL  set to 1 to fetch the entire repository instead of sparse checkout
set -e
REPO="${EXI2_REPO:-https://github.com/exi-ng/exi2-testsuite}"
REF="${EXI2_REF:-master}"
D="${EXI2_DIR:-fixtures/exi2}"

if [ -d "$D/.git" ]; then
    git -C "$D" remote set-url origin "$REPO"
    if [ "${EXI2_FETCH_ALL:-0}" != "1" ]; then
        git -C "$D" sparse-checkout set --no-cone \
            /data/interop-canonical/ \
            /encodings/canonical/ \
            /data/JSON/ \
            /config/testCases-restricted/ \
            /data/interop/ \
            /encodings/EfficientXML5.0/data/interop/ \
            /encodings/Canon/data/interop/ \
            /data/exi2/ \
            /encodings/exi2/
    fi
    git -C "$D" fetch -q --depth 1 --filter=blob:none origin "$REF"
    git -C "$D" checkout -q FETCH_HEAD
else
    rm -rf "$D"
    mkdir -p "$D"
    git -C "$D" init -q
    git -C "$D" remote add origin "$REPO"
    if [ "${EXI2_FETCH_ALL:-0}" != "1" ]; then
        git -C "$D" sparse-checkout set --no-cone \
            /data/interop-canonical/ \
            /encodings/canonical/ \
            /data/JSON/ \
            /config/testCases-restricted/ \
            /data/interop/ \
            /encodings/EfficientXML5.0/data/interop/ \
            /encodings/Canon/data/interop/ \
            /data/exi2/ \
            /encodings/exi2/
    fi
    git -C "$D" fetch -q --depth 1 --filter=blob:none origin "$REF"
    git -C "$D" checkout -q FETCH_HEAD
fi

echo "exi2-testsuite: $(git -C "$D" rev-parse --short HEAD) ($REPO @ $REF)"
du -sh "$D"
