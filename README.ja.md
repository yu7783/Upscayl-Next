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

[▶ 本編を音付きで見る（75秒）](https://yu7783.github.io/Upscayl-Next/ja/#video) · [紹介サイト](https://yu7783.github.io/Upscayl-Next/ja/) · [リリースノート](RELEASE_NOTES_v3.0.0.md) · [不具合を報告](https://github.com/yu7783/Upscayl-Next/issues)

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

## 3.0（Orion）の新しいところ

- **アプリとエンジンを作り直しました。** ElectronをやめてTauriとRustにし、拡大はアプリ内蔵の自作Vulkanエンジンで行います。
- **動画を画像ファイルに書き出しません。** コマはメモリ上でFFmpegとGPUの間を流れます。
- **独自の動画用2倍モデル「Orca SR Core」**
- **ライブプレビュー**: 設定を変えながら、画像の見えている部分をすぐ確認できます。
- **画像の「自動」**: ファイルを見て同梱モデルを選びます。**Effort**（Low・Medium・High・XHigh）で、混ぜるモデルの数を選べます。名前で選んだモデルは変えません。
- **所要時間の目安**: 開始前に表示します。何度か処理すると正確になります。
- **処理中に視聴**: できた部分から、元の映像と並べて確認できます。
- **変わらない部分の再利用**（動画）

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
- **Vulkanに対応したGPU**（内蔵GPUでも動きますが、大きいモデルは時間がかかります）
- **Microsoft Edge WebView2 ランタイム**（Windows 11には入っています。Setupは足りなければ導入します。ZIP版は起動時に案内します）
- 動画とGIFを扱う場合: **FFmpeg 5.1以降**（アプリ内のボタンで導入できます）
- HAT / DAT / SUPIRを使う場合のみ: **Python 3.10 または 3.11**

### Setup（おすすめ）

1. [最新版のページ](https://github.com/yu7783/Upscayl-Next/releases/latest)を開きます。
2. **`Upscayl-Next-Setup-3.0.0.exe`** をダウンロードして実行します。全ユーザー向けに入るため、管理者の確認が出ます。

3.0には、別配布のダウンローダーはありません。

### ZIP版

1. 同じページから **`Upscayl-Next-Setup-3.0.0.zip`** をダウンロードします。
2. 好きなフォルダーに展開し、`Upscayl-Next.exe` を実行します。

手で展開した版は自分では更新しません。新しい版を知らせて、ダウンロードページを開きます。

> [!NOTE]
> コード署名をしていないため、WindowsのSmartScreenが警告を出すことがあります。
> リリースの `SHA256SUMS.txt` と照合してから、「詳細情報」→「実行」を選んでください。
> `Get-FileHash .\Upscayl-Next-Setup-3.0.0.exe -Algorithm SHA256`

### 更新

起動時に新しい版を確認します。設定、レシピ、追加したモデルは残ります。

| 今の状態 | 方法 |
| --- | --- |
| `Upscayl-Next-Setup-….exe` で入れた2.0.3以降、またはダウンローダーで入れた2.0.3～2.1.1 | アプリ内で更新できます |
| ダウンローダーで入れた **2.1.2** | 2.1.2の不具合で、**アプリ内の更新はできません**。アプリを終了し、3.0.0のZIPをインストール先に上書き展開してください。またはアンインストールしてから3.0.0のSetupを実行してください |
| 2.0.2以前 | 3.0.0のSetupを実行してください |

ダウンローダーで入れた場合のインストール先は、通常 `%LOCALAPPDATA%\Programs\Upscayl-Next` です。
バージョン2で中断した動画は、続きからは再開できません。最初からやり直すボタンが出ます。

> [!WARNING]
> **古い版の一部は、アンインストールするとインストール先フォルダーを丸ごと削除します。**
> 対象は、`Upscayl-Next-Setup-….exe` で入れたv2.1.1以前と、v2.0.0以前のすべてです。
> 自分のファイルを入れている場合は、先に別の場所へ移してください。

## 使い方

1. 画像を選びます。フォルダーごと処理するときは一括処理をオンにします。
2. モデルを選びます。**「自動」** なら、**Effort** も選べます。
3. 出力先と倍率を選びます。
4. **アップスケール開始 🚀** を押します。

### モデルを比較する

1. 画像タブの上にある、複数モデル比較のスイッチをオンにします。
2. 画像と、2つ以上のモデルを選びます。
3. **「Nモデルで比較生成 🚀」** を押します。
4. スライダー、グリッド、レンズの3つの見方で比べます。

### 動画を高画質にする

1. **動画** タブを開くか、動画をウィンドウにドロップします。
2. FFmpegがない場合は **「FFmpegを導入する」** を押します。自分で入れたものを `PATH` に通しても使えます。
3. モデル、倍率、形式、画質、音声を選びます。
4. **「動画をアップスケール」** を押します。終わると、前後を並べて再生できます。

**差分処理**は、変わらない部分の扱いです。「オフ」、「完全一致のみ」（初期値。結果はオフと同じ）、「ノイズを無視」（速い代わりに、細かい粒子が失われることがあります）から選びます。

**処理中に視聴**には、「中断・レジューム用チェックポイントを保存」（初期値はオン）と、H.264のMP4かVP9のWebMでの出力が必要です。

## コマンドライン

```powershell
.\Upscayl-Next.exe --cli image -i photo.jpg -o .\out -s 4 | Out-Host
.\Upscayl-Next.exe --cli video -i clip.mp4 -o .\out -m orca-sr-core-x2 -s 2 | Out-Host
```

詳しくは [docs/CLI.md](docs/CLI.md)（英語）を見てください。

## 困ったとき

| 症状 | 対処 |
| --- | --- |
| GPUのメモリ不足 | アプリが小さい単位で自動的にやり直します。ほかのアプリを閉じる、倍率を下げる、軽いモデルを使う |
| GPUが応答しない | グラフィックドライバーを更新して、もう一度開始する |
| `FFmpeg was not found` | 動画タブの「FFmpegを導入する」を押すか、FFmpegの `bin` フォルダーを `PATH` に追加する。`ffprobe` も必要です |
| `Invalid GPU` | 設定の **GPU ID** を直す |
| SmartScreenの警告 | 署名がないためです。上の確認方法を使ってください |

## よくある質問

**無料ですか？**
はい。オープンソース（AGPL-3.0）です。モデルごとに別のライセンスがあり、Ultrasharpなど非商用のものもあります。

**GPUがなくても使えますか？**
Vulkan対応のGPUが必要です。

**自分のモデルを使えますか？**
はい。NCNN形式の `.param` と `.bin` を同じフォルダーに入れ、設定のカスタムモデルフォルダーで選びます。

**HAT / DAT / SUPIRを使うには？**
スタートメニューの **Upscayl-Next - Set up AI backend**（Setupで入れた場合）を実行します。詳しくは [native/README.md](native/README.md)（英語）を見てください。

## 開発

ソースからの実行とビルドは [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)（英語）にあります。

## ライセンスとクレジット

**AGPL-3.0** で公開しています。[LICENSE](LICENSE) を見てください。

本プロジェクトは、Nayam Amarshe氏とTGS963氏による [Upscayl](https://github.com/upscayl/upscayl) の派生版です。
モデルや協力者のクレジットは[英語版README](README.md#license-and-credits)にあります。

このREADMEの素材: 写真「Chelsea」はStefan van der Walt氏、「Coffee」はRachel Michetti氏、映像内のロケットの写真はSpaceX（いずれもCC0、scikit-imageより）、銀河の画像はNASA（パブリックドメイン）。アニメ調の絵は本プロジェクト用に制作しました。
