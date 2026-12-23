#!/usr/bin/env bash
# Install the native HAT/DAT/SUPIR Python backend into native/.venv.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
VENV="$ROOT/.venv"
PYTHON_BIN="${PYTHON_BIN:-python3}"

# spandrel requires Python < 3.12.
VERSION="$("$PYTHON_BIN" -c 'import sys; print("%d.%d" % sys.version_info[:2])')"
if [[ ! "$VERSION" =~ ^3\.(10|11)$ ]]; then
  echo "Python 3.10 or 3.11 is required (found $VERSION)." >&2
  echo "Set PYTHON_BIN to a supported interpreter, e.g. PYTHON_BIN=python3.11 ./native/setup.sh" >&2
  exit 1
fi

"$PYTHON_BIN" -m venv "$VENV"
"$VENV/bin/python" -m pip install pip==26.3

# The same versions for every build of PyTorch.
TORCH=($(grep -E '^torch(vision)?==' "$ROOT/requirements.txt" | tr -d '\r'))

if [[ "${1:-}" == "--cuda" ]]; then
  INDEX="${2:-cu126}"
  "$VENV/bin/python" -m pip install "${TORCH[@]}" \
    --index-url "https://download.pytorch.org/whl/$INDEX"
else
  "$VENV/bin/python" -m pip install "${TORCH[@]}"
fi

"$VENV/bin/python" -m pip install -r "$ROOT/requirements.txt"
if [[ -f "$ROOT/requirements-face.txt" ]]; then
  echo "Installing face restoration packages (GFPGAN / OpenCV)..."
  "$VENV/bin/python" -m pip install -r "$ROOT/requirements-face.txt" || \
    echo "Warning: GFPGAN packages could not be installed automatically." >&2
fi
"$VENV/bin/python" -c "import torch, spandrel, onnxruntime; print('torch', torch.__version__, 'cuda', torch.cuda.is_available()); print('spandrel', spandrel.__version__); print('onnxruntime', onnxruntime.__version__)"
"$VENV/bin/python" "$ROOT/upscayl_native/face_restore.py" --check

echo "Native backend + GFPGAN installed. See native/README.md for SUPIR setup."
