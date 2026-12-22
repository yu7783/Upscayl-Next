export type CatalogModelEngine = "ncnn" | "pytorch" | "onnx";

export type CatalogModelFile = {
  filename: string;
  url: string;
  sha256: string;
};

export type CatalogModelEntry = {
  id: string;
  name: string;
  description: string;
  engine: CatalogModelEngine;
  scale: number;
  tags: string[];
  sizeMB: number;
  license: string;
  homepage: string;
  files: CatalogModelFile[];
};

export type CatalogModelStatus = CatalogModelEntry & {
  installed: boolean;
  installedFiles: string[];
};

// Pinned to a commit so the files always match the checksums below.
const UPSCAYL_CUSTOM_MODELS_RAW =
  "https://raw.githubusercontent.com/upscayl/custom-models/4b6d2cfa59c7442af115dfc6e50fd8d7d40b96ef/models";

/**
 * Curated catalog of widely used open-source super-resolution models that can
 * be installed directly into the user's Custom Models folder.
 */
export const MODEL_CATALOG: CatalogModelEntry[] = [
  {
    id: "4xNomos8kSC",
    name: "4x Nomos8k SC (NCNN)",
    description:
      "Realistic photo upscaling with natural detail for clean or lightly compressed images.",
    engine: "ncnn",
    scale: 4,
    tags: ["photo", "general"],
    sizeMB: 32,
    license: "CC-BY-4.0",
    homepage: "https://github.com/Phhofm/models",
    files: [
      {
        filename: "4xNomos8kSC.param",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4xNomos8kSC.param`,
        sha256:
          "4576ed5c2fc5fa250d3c3d585ef02248f26abdfc1867088078f501fe71e5d61e",
      },
      {
        filename: "4xNomos8kSC.bin",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4xNomos8kSC.bin`,
        sha256:
          "da16e3880d87b177b7c6b659bbd880f8a101b868eb9ebc08d69eaa6d3edc4517",
      },
    ],
  },
  {
    id: "4xHFA2k",
    name: "4x HFA2k (NCNN)",
    description:
      "Anime and 2D illustration upscaling with clean line art.",
    engine: "ncnn",
    scale: 4,
    tags: ["anime", "illustration"],
    sizeMB: 32,
    license: "CC-BY-4.0",
    homepage: "https://github.com/Phhofm/models",
    files: [
      {
        filename: "4xHFA2k.param",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4xHFA2k.param`,
        sha256:
          "4576ed5c2fc5fa250d3c3d585ef02248f26abdfc1867088078f501fe71e5d61e",
      },
      {
        filename: "4xHFA2k.bin",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4xHFA2k.bin`,
        sha256:
          "8a135402b4f39286121b76abb47601a6b7b7e8d4f3e999a5aaa45ed277824fb4",
      },
    ],
  },
  {
    id: "4x_NMKD-Superscale-SP_178000_G",
    name: "NMKD Superscale SP (NCNN)",
    description:
      "Balanced all-purpose photo & JPEG-artifact removal model with natural grain preservation.",
    engine: "ncnn",
    scale: 4,
    tags: ["photo", "denoise", "general"],
    sizeMB: 64,
    license: "CC0-1.0",
    homepage: "https://github.com/upscayl/custom-models",
    files: [
      {
        filename: "4x_NMKD-Superscale-SP_178000_G.param",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4x_NMKD-Superscale-SP_178000_G.param`,
        sha256:
          "519bffb4912e295155d3cb5d6a29639d217ccca55f80962d8f677ef777a65b7a",
      },
      {
        filename: "4x_NMKD-Superscale-SP_178000_G.bin",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4x_NMKD-Superscale-SP_178000_G.bin`,
        sha256:
          "6ea113a9c9066b296ba147fa0939f704462bac000b42e6a79e8fb3b7526d67a4",
      },
    ],
  },
  {
    id: "4x_NMKD-Siax_200k",
    name: "NMKD Siax 200k (NCNN)",
    description:
      "Strong JPEG & compression restoration for degraded web photos and screenshots.",
    engine: "ncnn",
    scale: 4,
    tags: ["photo", "denoise", "restoration"],
    sizeMB: 64,
    license: "CC0-1.0",
    homepage: "https://github.com/upscayl/custom-models",
    files: [
      {
        filename: "4x_NMKD-Siax_200k.param",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4x_NMKD-Siax_200k.param`,
        sha256:
          "519bffb4912e295155d3cb5d6a29639d217ccca55f80962d8f677ef777a65b7a",
      },
      {
        filename: "4x_NMKD-Siax_200k.bin",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4x_NMKD-Siax_200k.bin`,
        sha256:
          "b2abdffa30fb15be752ac681e0c0edf8b543745c33a989aadc9d7d3394dd3110",
      },
    ],
  },
  {
    id: "4xLSDIRplusC",
    name: "4x LSDIRplusC (NCNN)",
    description:
      "Photo upscaler that also cleans up JPEG compression artifacts.",
    engine: "ncnn",
    scale: 4,
    tags: ["photo", "restoration"],
    sizeMB: 32,
    license: "CC-BY-4.0",
    homepage: "https://github.com/Phhofm/models",
    files: [
      {
        filename: "4xLSDIRplusC.param",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4xLSDIRplusC.param`,
        sha256:
          "4576ed5c2fc5fa250d3c3d585ef02248f26abdfc1867088078f501fe71e5d61e",
      },
      {
        filename: "4xLSDIRplusC.bin",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/4xLSDIRplusC.bin`,
        sha256:
          "6df18c714bb7d4ac63ca8a1fb1f1b2712fe3ef5a4b36f09bfa9b827da167ae81",
      },
    ],
  },
  {
    id: "realesr-animevideov3-x4",
    name: "Real-ESRGAN AnimeVideo v3 (NCNN)",
    description:
      "Ultra-fast compact model specifically engineered for high-FPS anime video upscaling.",
    engine: "ncnn",
    scale: 4,
    tags: ["anime", "video", "fast"],
    sizeMB: 1,
    license: "BSD-3-Clause",
    homepage: "https://github.com/xinntao/Real-ESRGAN",
    files: [
      {
        filename: "realesr-animevideov3-x4.param",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/realesr-animevideov3-x4.param`,
        sha256:
          "850a248e7c14c27e5bd8cf7265113a9441036a7db63963bb8aa5169d788a435e",
      },
      {
        filename: "realesr-animevideov3-x4.bin",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/realesr-animevideov3-x4.bin`,
        sha256:
          "548a36f9c3f4ab8da56cd3b13badf23968bee207b396dad14d04b830e5f2ab2d",
      },
    ],
  },
  {
    id: "RealESRGAN_General_x4_v3",
    name: "Real-ESRGAN General v3 (NCNN)",
    description:
      "Lightweight fast general-purpose model ideal for rapid video and batch processing.",
    engine: "ncnn",
    scale: 4,
    tags: ["general", "video", "fast"],
    sizeMB: 2,
    license: "BSD-3-Clause",
    homepage: "https://github.com/xinntao/Real-ESRGAN",
    files: [
      {
        filename: "RealESRGAN_General_x4_v3.param",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/RealESRGAN_General_x4_v3.param`,
        sha256:
          "22174924330297357434ad21ed0af7f4b820008d2a502b492754d130d4142714",
      },
      {
        filename: "RealESRGAN_General_x4_v3.bin",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/RealESRGAN_General_x4_v3.bin`,
        sha256:
          "85ee266b632a765a725425ba6a5620c088c8aa2939a03063b2d83b3462724cc1",
      },
    ],
  },
  {
    id: "uniscale_restore",
    name: "UniScale Restore (NCNN)",
    description:
      "Restoration-focused model for heavily compressed scans, old photos, and low-bitrate frames.",
    engine: "ncnn",
    scale: 4,
    tags: ["restoration", "denoise", "photo"],
    sizeMB: 32,
    license: "MIT",
    homepage: "https://github.com/upscayl/custom-models",
    files: [
      {
        filename: "uniscale_restore.param",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/uniscale_restore.param`,
        sha256:
          "4576ed5c2fc5fa250d3c3d585ef02248f26abdfc1867088078f501fe71e5d61e",
      },
      {
        filename: "uniscale_restore.bin",
        url: `${UPSCAYL_CUSTOM_MODELS_RAW}/uniscale_restore.bin`,
        sha256:
          "444397498efed02b5ea83094547456eba736d6aa41378f54b2e33c1f1ab25717",
      },
    ],
  },
];

export function filterModelCatalog<T extends CatalogModelEntry>(
  entries: T[],
  {
    query = "",
    tag = "",
    engine = "",
  }: { query?: string; tag?: string; engine?: string } = {},
): T[] {
  const q = query.trim().toLowerCase();
  const t = tag.trim().toLowerCase();
  const e = engine.trim().toLowerCase();

  return entries.filter((entry) => {
    if (e && entry.engine.toLowerCase() !== e) return false;
    if (t && !entry.tags.some((item) => item.toLowerCase() === t)) return false;
    if (!q) return true;
    const haystack = [
      entry.id,
      entry.name,
      entry.description,
      entry.engine,
      ...entry.tags,
    ]
      .join(" ")
      .toLowerCase();
    return haystack.includes(q);
  });
}

export function getCatalogTags(entries: CatalogModelEntry[] = MODEL_CATALOG): string[] {
  const set = new Set<string>();
  for (const entry of entries) {
    for (const tag of entry.tags) {
      set.add(tag);
    }
  }
  return Array.from(set).sort();
}
