#!/bin/sh
# Downloads EXIficient for JSON 1.0.4 and javax.json 1.0.4 into fixtures/jars
# alongside EXIficient 1.0.7. Needs curl. Run from the repository root.
set -e
sh fixtures/fetch-exificient.sh >/dev/null
R=https://repo1.maven.org/maven2
D=fixtures/jars
get() { curl -sSfL -o "$D/$(basename "$1")" "$R/$1"; }
get com/siemens/ct/exi/exificient-for-json/1.0.4/exificient-for-json-1.0.4.jar
get org/glassfish/javax.json/1.0.4/javax.json-1.0.4.jar
ls "$D"
