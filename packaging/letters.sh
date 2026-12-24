#!/bin/bash
# Copy StitchLetter, the model that reads the letters in a stitch file, and
# its license to FOLDER/letters:  packaging/letters.sh [--share] FOLDER
#
# Both are in letters/: stitchletter.onnx and LICENSE.txt. The model has a
# license of its own, and an app published from a fork has to leave it out.
# Without that folder ZigZag builds as usual, and Make Editable leaves letters
# as shapes (on a Mac, the system's own reader still finds some).
#
# --share: this copy is for other people, so its license can't be a draft.
# With no FOLDER it only checks.
set -euo pipefail
share=0
if [[ "${1:-}" == --share ]]; then
    share=1
    shift
fi
to="${1:-}"
from="$(cd "$(dirname "$0")/.." && pwd)/letters"
model="$from/stitchletter.onnx"
license="$from/LICENSE.txt"
sum=1edf609f5eab93b52bc95dd5e2ba9a35fd41611dce7c9948f7b05ef53279fe71

if [[ ! -f "$model" ]]; then
    echo "Building without StitchLetter: $model isn't there."
    # (Seen on the run's page, on GitHub.)
    if [[ -n "${GITHUB_ACTIONS:-}" ]]; then
        echo "::warning::Built without StitchLetter: letters in stitch files stay shapes."
    fi
    exit 0
fi
if command -v shasum >/dev/null; then is=$(shasum -a 256 "$model"); else is=$(sha256sum "$model"); fi
if [[ "${is%% *}" != "$sum" ]]; then
    echo "$model isn't the StitchLetter this ZigZag was made for." >&2
    exit 1
fi
if [[ ! -s "$license" ]]; then
    echo "StitchLetter goes with its license: $license isn't there." >&2
    exit 1
fi
if [[ $share == 1 ]] && head -1 "$license" | grep -q '^DRAFT'; then
    echo "StitchLetter's license is still a draft ($license)." >&2
    echo "Finish it, or move letters/ away to build without the model." >&2
    exit 1
fi
if [[ -n "$to" ]]; then
    mkdir -p "$to/letters"
    cp "$model" "$license" "$to/letters/"
fi
