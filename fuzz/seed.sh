#!/bin/sh
# Fills fuzz/corpus/<target> from the fixtures, and from fixtures/w3c
# when it is there. Targets that read flags first get them prepended;
# cexi starts from nothing. Run from the repository root; the corpus is
# git-ignored.
set -eu
c=fuzz/corpus
mkdir -p $c/xml $c/exi $c/exig $c/xsd $c/roundtrip $c/learn $c/cdom $c/csax $c/cexi \
    $c/json $c/validate $c/profile

# $1 target, $2 first bytes (octal, or "" for none), then files.
add() {
    t=$1 f=$2; shift 2
    for x in "$@"; do
        [ -f "$x" ] || continue
        out=$c/$t/$(printf '%s' "$x" | cksum | cut -d' ' -f1)
        if [ -n "$f" ]; then
            { printf "\\$f"; head -c 65536 "$x"; } > "$out"
        else
            head -c 65536 "$x" > "$out"
        fi
    done
}

xml=$(find fixtures/input fixtures/w3c/data -type f \( -name '*.xml' -o -name '*.svg' -o -name '*.xhtml' \) 2>/dev/null || true)
add xml 0 $xml
add roundtrip 0 $xml
add learn 0 $xml
# Two bytes: the grammars, the coding and the limits.
add profile '000\0\0000' $xml
add cdom "" $xml
exi=$(find fixtures/exificient -name '*.exi' ! -name '*complex*' 2>/dev/null; find fixtures/w3c/data -name '*.exi' 2>/dev/null | head -400)
complex=$(find fixtures/exificient -name '*complex*.exi' 2>/dev/null)
add exi 0 $exi
add exi 1 $complex
# Five bytes choose the reader's config, the pieces, where a handler
# stops and what is skipped.
add csax '001\0\0230\0377\0007' $xml
add csax '000\0\0230\0377\0007' $exi
add profile '020\0\0377' $exi
add csax '100\0\0230\0377\0007' $complex
add exig "" fixtures/input/*.exig schemas/*.exig
add xsd "" $(find fixtures/input -name '*.xsd') $(find fixtures/w3c/data -name '*.xsd' 2>/dev/null | head -400)
add xsd "" fuzz/fuzz_targets/support/xsd_1_1.xsd
add json 0 fixtures/input/json/*.json
add json 005 fixtures/exificient/json/*.exi
add validate 0 fuzz/fuzz_targets/support/validate.xml

for t in xml exi exig xsd roundtrip learn cdom csax cexi json validate profile; do
    printf '%-10s %s\n' $t "$(ls $c/$t | wc -l)"
done
