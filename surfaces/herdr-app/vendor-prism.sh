#!/bin/sh
# Rebuilds opsimath/prism.js from the prismjs npm package: the core and the
# languages below, each after the ones it extends.
set -eu

VERSION=1.30.0
INTEGRITY=sha512-DEvV2ZF2r2/63V+tK8hQvrR2ZGn10srHbXviTlcv7Kpzw8jWiNTqbVgjO3IY8RxrrOUF8VPMQQFysYYYv0YZxw==
LANGUAGES="markup css clike javascript typescript c cpp arduino csharp java kotlin swift go python rust toml yaml json bash sql diff makefile cmake verilog vhdl"

here=$(cd "$(dirname "$0")" && pwd)
work="${TMPDIR:-/tmp}/opsimath-prism-$VERSION"
mkdir -p "$work"
cd "$work"

npm pack "prismjs@$VERSION" --silent >/dev/null
sum=$(openssl dgst -sha512 -binary "prismjs-$VERSION.tgz" | base64 -w0)
if [ "sha512-$sum" != "$INTEGRITY" ]; then
    echo "prismjs-$VERSION.tgz does not match the expected checksum" >&2
    exit 1
fi
tar xzf "prismjs-$VERSION.tgz"

{
    echo "// Prism $VERSION, Copyright (c) 2012 Lea Verou, MIT, https://prismjs.com. Built by vendor-prism.sh; do not edit."
    echo "// Languages: $LANGUAGES."
    # The core looks for a browser's globals; inside this function it finds none.
    echo "const Prism = (function (window, self, module, global) {"
    cat package/components/prism-core.min.js
    echo
    echo "return Prism; })();"
    for language in $LANGUAGES; do
        cat "package/components/prism-$language.min.js"
        echo
    done
    echo "export default Prism;"
} > "$here/opsimath/prism.js"
mkdir -p "$here/../../third_party/prism"
cp package/LICENSE "$here/../../third_party/prism/LICENSE"
