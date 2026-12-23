"""Optional face restoration post-processor for Upscayl-Next.

Supports GFPGAN (`gfpgan`) and CodeFormer (`facexlib` + `basicsr`) when
installed in the native Python environment. When invoked with `--check`, prints
a JSON readiness report to stdout and exits 0.

Usage:
  python face_restore.py --check
  python face_restore.py --download-weights
  python face_restore.py --input in.png --output out.png --strength 0.7 --engine auto
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
import sys
import urllib.request
from pathlib import Path

# Weights are pickle files, so loading a replaced one runs its code. Every file
# is compared with its SHA-256 before use. The GitHub releases publish no
# digest; these are the Git LFS hashes that several independent Hugging Face
# repositories list for files of the same size as the release assets.
CACHE_DIR = Path.home() / ".cache" / "upscayl-next"
GITHUB = "https://github.com/"
GFPGAN_WEIGHT = (
    "gfpgan/GFPGANv1.4.pth",
    GITHUB + "TencentARC/GFPGAN/releases/download/v1.3.0/GFPGANv1.4.pth",
    "e2cd4703ab14f4d01fd1383a8a8b266f9a5833dacee8e6a79d3bf21a1b6be5ad",
)
# facexlib looks for these in "gfpgan/weights" below the working directory and
# downloads them unchecked when they are missing, so they are put there first.
FACEXLIB_WEIGHTS = (
    (
        "gfpgan/weights/detection_Resnet50_Final.pth",
        GITHUB + "xinntao/facexlib/releases/download/v0.1.0/detection_Resnet50_Final.pth",
        "6d1de9c2944f2ccddca5f5e010ea5ae64a39845a86311af6fdf30841b0a5a16d",
    ),
    (
        "gfpgan/weights/parsing_parsenet.pth",
        GITHUB + "xinntao/facexlib/releases/download/v0.2.2/parsing_parsenet.pth",
        "3d558d8d0e42c20224f13cf5a29c79eba2d59913419f945545d8cf7b72920de2",
    ),
)


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def ensure_weight(weight: tuple[str, str, str]) -> Path:
    """Return the verified file, downloading it when missing or damaged."""
    name, url, expected = weight
    target = CACHE_DIR / name
    if target.is_file():
        if _sha256(target) == expected:
            return target
        target.unlink()
    target.parent.mkdir(parents=True, exist_ok=True)
    # Renamed once verified, so a partial download is never taken for the model.
    part = target.with_name(f"{target.name}.{os.getpid()}.part")
    try:
        urllib.request.urlretrieve(url, part)
        if _sha256(part) != expected:
            raise RuntimeError(f"SHA-256 mismatch for the download of {target.name}")
        os.replace(part, target)
    finally:
        part.unlink(missing_ok=True)
    return target


def detect_engines() -> list[str]:
    engines: list[str] = []
    if importlib.util.find_spec("gfpgan") is not None:
        engines.append("gfpgan")
    if (
        importlib.util.find_spec("facexlib") is not None
        and importlib.util.find_spec("basicsr") is not None
    ):
        engines.append("codeformer")
    return engines


def _ensure_torchvision_compat() -> None:
    """Provide `torchvision.transforms.functional_tensor` shim for basicsr on torchvision >= 0.18."""
    try:
        import torchvision.transforms.functional_tensor  # type: ignore  # noqa: F401
    except Exception:
        try:
            import types
            import torchvision.transforms.functional as _F

            mod = types.ModuleType("torchvision.transforms.functional_tensor")
            mod.rgb_to_grayscale = _F.rgb_to_grayscale  # type: ignore[attr-defined]
            sys.modules["torchvision.transforms.functional_tensor"] = mod
        except Exception:
            pass


def restore_with_gfpgan(
    input_path: str,
    output_path: str,
    strength: float,
    model_path: str | None,
) -> None:
    _ensure_torchvision_compat()
    import cv2
    import numpy as np
    from gfpgan import GFPGANer

    input_path = os.path.abspath(input_path)
    output_path = os.path.abspath(output_path)
    weight_path = os.path.abspath(model_path) if model_path else None

    for weight in FACEXLIB_WEIGHTS:
        ensure_weight(weight)
    if not weight_path:
        weight_path = str(ensure_weight(GFPGAN_WEIGHT))
    # The working directory may be the installation folder or read-only.
    os.chdir(CACHE_DIR)

    restorer = GFPGANer(
        model_path=weight_path,
        upscale=1,
        arch="clean",
        channel_multiplier=2,
        bg_upsampler=None,
    )

    # cv2.imread/imwrite cannot open non-ASCII paths on Windows, so NumPy and
    # Python do the file access.
    img = cv2.imdecode(np.fromfile(input_path, dtype=np.uint8), cv2.IMREAD_UNCHANGED)
    if img is None:
        raise RuntimeError(f"Could not read image: {input_path}")

    alpha_channel = None
    bgr = img
    if img.ndim == 3 and img.shape[2] == 4:
        alpha_channel = img[:, :, 3]
        bgr = img[:, :, :3]

    _, _, restored = restorer.enhance(
        bgr,
        has_aligned=False,
        only_center_face=False,
        paste_back=True,
        weight=max(0.0, min(1.0, strength)),
    )

    if restored is None:
        restored = bgr
    else:
        w = max(0.0, min(1.0, strength))
        if w < 1.0:
            restored = np.clip(
                bgr.astype(np.float32) * (1.0 - w) + restored.astype(np.float32) * w,
                0,
                255,
            ).astype(np.uint8)

    if alpha_channel is not None:
        restored = cv2.merge(
            [restored[:, :, 0], restored[:, :, 1], restored[:, :, 2], alpha_channel]
        )

    encoded_ok, encoded = cv2.imencode(Path(output_path).suffix or ".png", restored)
    if not encoded_ok:
        raise RuntimeError(f"Could not encode image: {output_path}")
    Path(output_path).write_bytes(encoded.tobytes())


def main() -> int:
    parser = argparse.ArgumentParser(description="Upscayl-Next Face Restoration")
    parser.add_argument("--check", action="store_true", help="Print availability JSON")
    parser.add_argument(
        "--download-weights", action="store_true", help="Download the model files"
    )
    parser.add_argument("--input", type=str, help="Input image path")
    parser.add_argument("--output", type=str, help="Output image path")
    parser.add_argument("--strength", type=float, default=0.7, help="Blend weight 0..1")
    parser.add_argument("--engine", type=str, default="auto", choices=["auto", "gfpgan"])
    parser.add_argument("--model-path", type=str, default=None, help="Optional weights path")
    args = parser.parse_args()

    engines = detect_engines()
    if args.check:
        print(
            json.dumps(
                {
                    "available": "gfpgan" in engines,
                    "engines": engines,
                    "python": sys.executable,
                }
            )
        )
        return 0

    if args.download_weights:
        try:
            for weight in (GFPGAN_WEIGHT, *FACEXLIB_WEIGHTS):
                print(ensure_weight(weight))
            return 0
        except Exception as exc:
            print(f"Download failed: {exc}", file=sys.stderr)
            return 1

    if not args.input or not args.output:
        print("Missing --input or --output", file=sys.stderr)
        return 2

    if "gfpgan" not in engines:
        print(
            "Face restoration backend (gfpgan) is not installed. "
            "Install with: pip install gfpgan opencv-python",
            file=sys.stderr,
        )
        return 3

    try:
        restore_with_gfpgan(args.input, args.output, args.strength, args.model_path)
        return 0
    except Exception as exc:
        print(f"Face restoration failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
