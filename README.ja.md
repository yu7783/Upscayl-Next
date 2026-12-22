<div align="center">

<img src="resources/128x128.png" width="96" alt="">

# Upscayl-Next

**画像も動画も、AIでくっきり大きく。すべて自分のWindows PCの中で**

[![最新版](https://img.shields.io/github/v/release/yu7783/Upscayl-Next?style=for-the-badge)](https://github.com/yu7783/Upscayl-Next/releases/latest)
[![ダウンロード数](https://img.shields.io/github/downloads/yu7783/Upscayl-Next/total.svg?style=for-the-badge)](https://github.com/yu7783/Upscayl-Next/releases)
![Windows 10 / 11](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4?style=for-the-badge)
[![AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-6f42c1?style=for-the-badge)](LICENSE)

[English](README.md) · **日本語**

[<img src="docs/media/preview-ja.webp" width="800" alt="紹介映像のプレビュー。クリックすると音付きで再生できます">](https://yu7783.github.io/Upscayl-Next/ja/#video)

### [⬇️ Windows版をダウンロード](https://github.com/yu7783/Upscayl-Next/releases/latest)

[▶ 本編を音付きで見る（75秒）](https://yu7783.github.io/Upscayl-Next/ja/#video) · [紹介サイト](https://yu7783.github.io/Upscayl-Next/ja/) · [リリースノート](RELEASE_NOTES_v2.1.0.md) · [不具合を報告](https://github.com/yu7783/Upscayl-Next/issues)

</div>

## 違いを見る

<img src="docs/media/demo-ja.gif" width="800" alt="アプリの比較スライダー。小さな猫の写真がくっきりする様子">

### 写真

![猫の写真の4倍拡大前後](docs/media/photo-cat.jpg)

![コーヒーカップの4倍拡大前後](docs/media/photo-coffee.jpg)

### アニメ・イラスト

![アニメ調イラストの4倍拡大前後](docs/media/anime.jpg)

### アニメ動画

<img src="docs/media/anime-video.gif" width="640" alt="アニメ調の動画。左が240×160、右が960×640">

どれも、このアプリのモデルで実際に処理した結果で、修正は加えていません。写真は「Upscayl-Nextスタンダード」、イラストは「デジタルアート」、動画は `realesr-animevideov3-x4`（📦 モデルカタログから無料で入手）を使いました。左側は、小さな元画像をAIなしで拡大したものです。

## できること

| | |
| --- | --- |
| 🖼 **画像** | 1枚でもサブフォルダーごとでも、最大16倍に拡大。透過もそのまま |
| 🎬 **動画** | 音声と字幕の保持、切り出し、フレーム補間、中断した処理の再開 |
| 🎞 **GIF・漫画** | GIFアニメはGIFのまま、CBZはCBZのまま高画質化 |
| 🖱 **右クリック** | エクスプローラーから直接開いて処理 |
| 🔍 **モデル比較** | 1枚の画像を複数のモデルで処理し、並べて比較 |
| 📋 **キュー** | 画像・フォルダー・動画をためて順番に処理 |
| 📦 **モデルカタログ** | アプリ内でモデルを追加。SHA-256で検証 |
| 🙂 **顔の修復** | GFPGANで顔を補正（追加のAI機能が必要） |
| 🧠 **HAT / DAT / SUPIR** | PyTorchやONNXの高度なモデルに対応（追加のAI機能が必要） |
| 💻 **コマンドライン** | 自動化に対応。[docs/CLI.md](docs/CLI.md)（英語） |

![アプリで3つのモデルを比較している画面](docs/media/compare-ja.jpg)

処理はすべて自分のPCの中で行い、画像を外部に送りません。

Upscayl-Nextは、[Upscayl](https://github.com/upscayl/upscayl) をもとにしたWindows向けの派生版です。
違いは[本家からの変更点](docs/CHANGES_FROM_UPSTREAM.md)（英語）にまとめています。
LinuxとmacOSの方は、本家の[Upscayl](https://github.com/upscayl/upscayl/releases)をお使いください。

## インストール

### 必要なもの

- Windows 10 / 11（64ビット）
- **Vulkan対応のGPU**（CPU内蔵GPUの多くは対象外です）
- 空き容量2 GB以上
- 動画とGIFを扱う場合: **FFmpeg**（アプリ内のボタンで導入できます）
- HAT / DAT / SUPIRを使う場合のみ: **Python 3.10 または 3.11**

### インストーラー（おすすめ）

1. [最新版のページ](https://github.com/yu7783/Upscayl-Next/releases/latest)を開きます。
2. **`Upscayl-Next-Installer-2.0.3.exe`** をダウンロードして実行します。
3. インストール先とショートカットを選びます。最新版が自動でダウンロードされ、SHA-256で検証されます。
4. スタートメニューかデスクトップから **Upscayl-Next** を起動します。

> [!NOTE]
> コード署名をしていないため、WindowsのSmartScreenが警告を出すことがあります。
> 下の方法でファイルを確認してから、「詳細情報」→「実行」を選んでください。

### ZIP版

1. 同じページから **`Upscayl-Next-Setup-2.0.3.zip`** をダウンロードします。
2. 好きなフォルダーに展開し、`Upscayl-Next.exe` を実行します。

### 更新

v2.0.3からは、起動時に新しい版が案内され、アプリの中で更新できます。
v2.0.2以前からは、新しいインストーラーを今のインストール先に上書きで実行してください。どちらも設定と追加したモデルは残ります。

> [!WARNING]
> **v2.0.0以前のアンインストーラーは、インストール先フォルダーを丸ごと削除します。**
> 自分のファイルを入れている場合は、先に別の場所へ移してください。v2.0.1で修正しました。

### ダウンロードしたファイルの確認

下のSHA-256と照合できます。リンク先では、数十種類のウイルス対策エンジンによる検査結果を見られます。

| ファイル | SHA-256 | 検査結果 |
| --- | --- | --- |
| `Upscayl-Next-Installer-2.0.3.exe` | `061acf25fadc6f60c8cf545ccf107e045fd5a35c01df9bc104b214bd7b337b31` | [VirusTotal](https://www.virustotal.com/gui/file/061acf25fadc6f60c8cf545ccf107e045fd5a35c01df9bc104b214bd7b337b31) |
| `Upscayl-Next-Setup-2.0.3.exe` | `3b26c9cde80f868d6fab589f10c6910fbc849edf8e734d56369eee89f6ca2800` | [VirusTotal](https://www.virustotal.com/gui/file/3b26c9cde80f868d6fab589f10c6910fbc849edf8e734d56369eee89f6ca2800) |
| `Upscayl-Next-Setup-2.0.3.zip` | `650042dddfd7dcd5171ce3c4a5b534dcc9b68f0e145d0bbf5ef4b3fa89987c8d` | [VirusTotal](https://www.virustotal.com/gui/file/650042dddfd7dcd5171ce3c4a5b534dcc9b68f0e145d0bbf5ef4b3fa89987c8d) |

PowerShellでの確認方法:

```powershell
Get-FileHash .\Upscayl-Next-Installer-2.0.3.exe -Algorithm SHA256
```

## 使い方

1. モデルを選びます。写真、イラスト、文字、軽量などがあります。
2. 画像を選びます。フォルダーごと処理するときは一括処理をオンにします。
3. 出力先と倍率を選びます。
4. **アップスケール開始 🚀** を押します。

### モデルを比較する

1. 画像タブの上にある、複数モデル比較のスイッチをオンにします。
2. 画像と、2つ以上のモデルを選びます。
3. **「Nモデルで比較生成 🚀」** を押します。
4. スライダー、グリッド、レンズの3つの見方で比べます。

### 動画を高画質にする

1. FFmpegがない場合は、動画タブの **「FFmpegを導入する」** を押します。自分で入れたものを `PATH` に通しても使えます。
2. **動画** タブを開くか、動画をウィンドウにドロップします。
3. モデル、倍率、形式、画質、音声を選びます。
4. **「動画をアップスケール」** を押します。終わると、前後を並べて再生できます。

## 困ったとき

| 症状 | 対処 |
| --- | --- |
| `vkAllocateMemory failed -2` | GPUのメモリ不足です。ほかのアプリを閉じる、倍率を下げる、軽いモデルを使う、ドライバーを更新する |
| `FFmpeg was not found` | 動画タブの「FFmpegを導入する」を押すか、自分で入れたFFmpegの `bin` フォルダーを `PATH` に追加する。`ffprobe` も必要です |
| `No frames were extracted` | 動画が再生できるか、FFmpegが対応する形式か確認する |
| `Invalid GPU` | 設定の **GPU ID** を直すか、外付け・専用GPUを選ぶ |
| SmartScreenの警告 | 署名がないためです。上の「ダウンロードしたファイルの確認」を見てください |

## よくある質問

**無料ですか？**
はい。オープンソース（AGPL-3.0）です。モデルごとに別のライセンスがあり、Ultrasharpなど非商用のものもあります。

**GPUがなくても使えますか？**
Vulkan対応のGPUが必要です。

**自分のモデルを使えますか？**
はい。NCNN形式の `.param` と `.bin` を同じフォルダーに入れ、設定のカスタムモデルフォルダーで選びます。

**HAT / DAT / SUPIRを使うには？**
インストール時に追加のAI機能を選ぶか、あとからスタートメニューの **Upscayl-Next – Set up AI backend** を実行します。詳しくは [native/README.md](native/README.md)（英語）を見てください。

## 開発

ソースからの実行とビルドは [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)（英語）にあります。

## ライセンスとクレジット

**AGPL-3.0** で公開しています。[LICENSE](LICENSE) を見てください。

本プロジェクトは、Nayam Amarshe氏とTGS963氏による [Upscayl](https://github.com/upscayl/upscayl) の派生版です。
モデルや協力者のクレジットは[英語版README](README.md#license-and-credits)にあります。

このREADMEの素材: 写真「Chelsea」はStefan van der Walt氏、「Coffee」はRachel Michetti氏、映像内のロケットの写真はSpaceX（いずれもCC0、scikit-imageより）、銀河の画像はNASA（パブリックドメイン）。アニメ調の絵は本プロジェクト用に制作しました。
