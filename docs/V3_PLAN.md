# Upscayl-Next V3.0.0 計画

コードネーム: **Orion**。独自モデルの名前: **Orca SR**（`orca-sr-core-x2` 万能、`orca-sr-real-x2` 実写、`orca-sr-anime-x2` アニメ、画面の「Orca SR Auto」が自動切り替えと自動混合）

## Context（なぜやるか）

v2.1.2はElectronアプリで、処理のたびに`upscayl-bin`（ncnn）を外部プロセスとして起動している。動画は全コマをJPG/PNGに書き出してから処理する。V3では次の2つを行う。

1. **Electronをやめる** → Tauri 2 + Rust。React画面は流用する
2. **エンジンを自作に替える** → Rust + Vulkan。NVIDIA / AMD / Intel共通で動かす

| 速度目標（内蔵GPUのみ、基準機: Ryzen 5 5625Uノート） | 上限 |
| --- | --- |
| 720p画像 1枚 x2 | 10秒 |
| 720p 30秒映像 x2 | 300秒 |

## 結論: エンジンだけでは届かず、x2専用モデルも必要

5625Uの内蔵GPU（Vega 7基）の理論上限は、FP16で約2.9〜3.2 TFLOPS。必要な速度を`.param`の演算量から計算した。画像は推論に8秒、動画は1コマ0.317秒使える前提。

| モデル | 720p 1枚の演算量 | 目標に必要な実効速度 | 判定 |
| --- | --- | --- | --- |
| 今の標準（x4、RRDB 23段） | 33.0 TFLOP | 4.1 TFLOPS | 理論上限を超える |
| **x2専用 23段**（RealESRGAN_x2plus型） | 8.3 | 1.0 | ぎりぎり（上限の約35%） |
| **x2専用 6段** | 2.6 | 0.33 | 余裕あり |
| 今の動画用（animevideov3-**x2**） | 1.1/コマ | 3.5 TFLOPS | 理論上限を超える |
| 小型x2（48ch・8層） | 0.32/コマ | 1.0 | ぎりぎり |
| **小型x2（32ch・8層）** | 0.14/コマ | 0.45 | 本命 |
| 小型x2（24ch・8層） | 0.08/コマ | 0.26 | 予備 |

- 今の`realesr-animevideov3-x2`は、内部でx4を計算してから半分に縮小している。x2でも速くならないのはこのため。
- 実効速度は実機で測るまで分からない。そのため**エンジンとモデルを先に作り、合否を確かめてからアプリを移行する**。

### 合格条件
- 電源接続、3回連続で合格。画像は「開始を押す→PNG保存完了」で、アプリ起動直後の1回目も含む
- 動画は30fps・900コマのH.264、音声付き。出力は1440pのH.264で、開始からファイル完成まで
- **差分処理と重複コマの省略はオフ**、動きの多い映像で測る。省略による高速化は上乗せとして扱う
- 60fps映像はコマ数が2倍なので目標の対象外。予測時間を画面に出す

## 構成

```
crates/upn-engine   自作エンジン（ash + GLSL→SPIR-Vをビルド時に埋め込み）
crates/upn-media    FFmpeg連携、画像の読み書き、メタデータ
crates/upn-core     ジョブ、キュー、モデル、設定、更新（electron/commandsの移植先）
crates/upn-cli      今と同じ引数のCLI（docs/CLI.mdと互換）
crates/upn-bench    単体で動く計測ツール
src-tauri/          ウィンドウ、IPC、ローカルファイル表示
renderer/           既存のReact画面（ほぼそのまま）
training/           小型モデルの学習スクリプト
```

### 自作エンジン
- **モデル形式**: ncnnの`.param/.bin`をそのまま読む。同梱モデルの演算は10種類だけ（Input, Convolution, ReLU, PReLU, Concat, Split, Eltwise, BinaryOp, Interp, PixelShuffle）。x2専用用にPixelUnshuffleを足す
- **高速化**: FP16演算、3x3畳み込みのWinograd、畳み込みと活性化の統合、Concatのコピー省略、メモリ再利用、内蔵GPUの共有メモリへの直接読み書き
- **GPU別の最適化**: 初回に数種類の計算方法を短時間で測り、最速のものを保存する。行列演算の専用機能（VK_KHR_cooperative_matrix）は対応GPUだけで使う。基準機のVegaでは使えない見込みなので前提にしない
- **安定性**: Windowsは約2秒応答しないGPU処理を強制終了するため、1回の送信を0.2秒程度に分割する。メモリ不足時のタイル縮小は`common/vulkan-memory.ts`の段階を引き継ぐ
- **常駐**: モデルとシェーダーを読み込んだまま使い回す
- **予備**: 未対応の演算を含むカスタムモデルは`upscayl-bin`、PyTorch/ONNX/SUPIRは今のPython（`native/`）で動かす。振り分けは`common/model-runtime.ts`に「自作エンジン」を追加する

### 動画処理
FFmpegで復号 → メモリ上でGPUへ → 色変換と拡大をGPUで実行 → FFmpegで符号化（基準機は`h264_amf`）。**コマを画像ファイルに書かない**。

- `common/video-upscayl-helpers.ts`の引数生成、色・HDR・字幕の処理は、テストごとRustへ移植する
- 途中再開は今の区間分割方式を続ける。v2の未完了セッションはエンジンが違うので再開せず、「同じ設定で最初からやり直す」ボタンを出す
- フレーム補間は今のRIFE/FFmpeg方式を残す（画像ファイルを経由するため目標の対象外）

### モデル
1. **まず学習なしで測る。** 画像は公開済みのRealESRGAN_x2plus（BSD-3）を変換して使う
2. **動画用の32ch・8層モデルは学習する。** 公開モデルにも候補はあるが、非商用のものが混ざる。同梱するものはライセンスを1つずつ確認する
3. 学習は**Google Colab**で行う。`training/`に、ブラウザーで開いて順に実行するだけのノートブックを用意する。Colabは使えるGPUの種類や時間が保証されず、途中で切断されることもあるため、途中経過をGoogleドライブに保存して続きから再開できるようにする。まず無料枠で進め、有料プランが必要になりそうなら、その前に相談する
4. 手本はBSD-3のモデルだけにする。RemacriやUltrasharpは非商用なので使わない
5. x2plusが10秒を超えたら、6〜12段のx2モデルも同じ方法で学習する

x2を選ぶとx2専用モデルを自動で使う。x3/x4と既存モデルも今まで通り選べる。

### Electronからの移行
- **画面**: `window.electron`を使うのは20ファイル・64か所。同じ形の互換層`renderer/lib/bridge.ts`を作り、各画面の変更を最小にする
- **ローカルファイル**: `file:///`と`public:///`の約15か所を共通関数に置き換える。動画のシーク（Range要求）が大きなファイルで動くかを最初に確認する
- **ドロップ**: `getPathForFile`は使えなくなるので、Tauriのドロップイベントに替える
- **保存場所**: `%APPDATA%\Upscayl-Next`を使い続ける。カスタムモデル、FFmpeg、キューはそのまま使える
- **設定**: 初回起動時にElectronのLocal Storage（LevelDB）をコピーして読み、新しい`settings.json`へ移す。レシピと利用統計も対象。元データは消さない
- **置き換え**: sharp→Rustの画像ライブラリ、exiftool→Rustでのメタデータコピー、未使用のFirebaseは削除
- **対象OS**: 今と同じく正式対応はWindowsのみ。mac/Linux配布用の設定は削除する

### v2からの更新（最重要の互換条件）
配布済みのv2は変更できないので、v3の配布物を合わせる。

- ZIP名は`Upscayl-Next-Setup-3.0.0.zip`、中に`Upscayl-Next.exe`と**`resources/app.asar`という名前の目印ファイル**を入れる。これがないと、v2のアプリ内更新（`electron/commands/auto-update.ts`）と配布済みインストーラー（`installer/main.js`の`validateExtractedPackage`）が失敗する
- `latest.yml`と`SHA256SUMS.txt`も引き続き公開し、Setup.exeはelectron-updaterのサイレント更新を受け付ける
- 残ったElectronのファイルは、v2のファイル一覧にあるものだけを初回起動時に削除する。ユーザーのファイルには触れない（`build/upn-files.nsh`の方針を維持）
- ZIP更新ではWebView2が入らないので、起動時に確認し、なければ導入を案内する
- Electron製の`installer/`は廃止し、Tauri標準のNSISに`build/upn-files.nsh`の保護処理を組み込んだSetup.exeに一本化する

## 新機能（V3.0.0に入れるもの）

| 機能 | 内容 |
| --- | --- |
| 即時プレビュー | 見えている範囲だけを先に処理。モデルや設定を変えると、古い処理を中断してすぐ更新 |
| 自動モデル選択と時間予測 | 写真/アニメ/文字を判別してモデルを提案（自動変更はしない）。初回のGPU計測から所要時間を開始前に表示 |
| 自動切り替えと自動混合 | モデル一覧に「自動」を追加。動画はアニメ用・実写用の特化モデルを学習し、場面ごとに内容に合わせて重みを混ぜる（速さは1つのときと同じ）。画像は同梱モデルから選ぶ。名前で選んだモデルは変えない |
| 動画の差分処理 | 変化した部分とその周囲だけを再計算。完全一致の部分は結果も同じ。ノイズを無視する設定では定期的に全体を更新し、誤差をためない |
| 再生しながら確認 | 完成した区間から順に、元映像と並べて再生。H.264以外は軽い確認用映像を作る |

**3.1以降の候補**: エンジン内蔵のAIフレーム補間、`.pth/.onnx`の直接読み込み、監視フォルダー、静音・バッテリー優先モード、GPUなしPC向けCPU処理、AV1出力、ノイズ除去の強さ調整、他アプリから使えるローカルAPI

## 進め方

| 段階 | 作業 | 次へ進む条件 |
| --- | --- | --- |
| 0. 計測 | `upn-bench`を作り、5625UでGPUの対応機能とv2.1.2の時間を測る | 基準値が揃う |
| 1. エンジン | 全同梱モデルを動かし、最適化する | 32ビット計算の結果に対する誤差が、ncnnと同程度 |
| 2. x2モデル | x2plusの変換、小型モデルの学習 | **画像10秒以内** |
| 3. 動画 | メモリ直結の処理、再開、音声・字幕 | **動画300秒以内** |
| 4. Tauri移行 | 画面の接続、`electron/`とCLIの移植 | v2の全機能の対応表がすべて完了 |
| 5. 新機能 | 上の4つ | 各機能のテスト合格 |
| 6. 配布 | 更新、設定移行、文書 → 3.0.0-beta → 3.0.0 | v2.1.2からの更新テスト合格 |

- 段階2・3で届かなければ、48→32→24chのように小さいモデルへ下げる。それでも届かなければ、**実測値を見せて相談してから**進める
- v2は段階6までそのまま動く状態を保ち、`electron/`と`installer/`は最後に削除する
- **5625UのPCを借りるのは段階0・2・3・6**。その時点で接続をお願いする

### 状況
作業の現在地と次の手順は[V3_HANDOVER.md](V3_HANDOVER.md)。

- [x] 段階0: 計測ツール`upn-bench`（`scripts/package-bench.sh`でWindows用ZIPを作成）
- [x] 段階0: 5625Uでの計測（結果は引継書）
- [x] 段階1: 全同梱モデルを自作エンジンで実行し、精度を確認
- [ ] 段階1: Winogradなどの最適化（リリース後）
- [x] 段階2: 動画用x2モデル（40ch・8層、`models/orca-sr-core-x2`）
- [ ] 段階2: 画像用x2モデル（同梱していない）
- [x] 段階3: 動画の処理。5625Uで900コマが231.5秒（目標300秒以内）
- [x] 段階4: Tauriへの移行（対応表は[V3_PARITY.md](V3_PARITY.md)）
- [x] 段階5: 新機能（専用モデルは1回目が不採用のため、自動混合はCoreだけ）
- [ ] 段階6: 配布（[V3_RELEASE_CHECKLIST.md](V3_RELEASE_CHECKLIST.md)）。`electron/`、`cli/`、`installer/`の削除もリリース前に行う

## 主な変更ファイル
- 移植元: `electron/commands/*`（特に`video-upscayl.ts`、`job-queue.ts`、`auto-update.ts`）、`electron/utils/*`、`common/*`、`cli/upscayl-cli.ts`
- 変更: `renderer/`の上記箇所、`renderer/pages/_document.tsx`（CSP）、`common/model-catalog.ts`、`common/model-profiles.ts`、`build/upn-files.nsh`、`scripts/test-setup.ps1`、`.github/workflows/build-windows.yml`、`package.json`
- 文書: README（日英）、`docs/DEVELOPMENT.md`、`docs/CLI.md`、`build/THIRD_PARTY_NOTICES.txt`、`RELEASE_NOTES_v3.0.0.md`

## 検証
- **精度**: 32ビット計算の結果を正解とし、全同梱モデルで誤差を`upscayl-bin`と比較（深いモデルではncnn自身も正解から最大10/255ほどずれるため、ncnnとの差だけでは判定できない）。CIではソフトウェア版Vulkan（lavapipe）を使う。タイルの継ぎ目、奇数サイズ、透過も確認
- **速度**: 5625Uで`upn-bench`と実アプリの両方を測定。CIにはGPUがないので速度は判定しない
- **画質**: 新しいx2モデルと、今の標準モデルのx2出力を見本画像で比較。最終判断はユーザーが目で行う
- **機能**: 既存の20個のテストを、画面側はそのまま、移植分は同じ条件でRustのテストにする（`npm test` + `cargo test`）
- **更新**: `scripts/test-setup.ps1`を拡張し、v2.1.2のSetup版・フォルダー版の両方から更新。設定の引き継ぎ、ユーザーのファイルの保護、アンインストールを確認
- **安定性**: 長時間動画、途中停止と再開、メモリ不足、処理中のGPUドライバー再起動

## 未確認の点
- 5625UのWindowsドライバーが対応するVulkan機能（段階0で確認）
- Tauriの更新機能とNSISの細かい仕様。公式サイトをこの環境から開けなかったため、段階4の前に確認する
- 動画の読み書きも含めた、映像全体の処理時間

参考: [5625Uの仕様](https://www.notebookcheck.net/AMD-Ryzen-5-5625U-Processor-Benchmarks-and-Specs.590122.0.html) / [同じGPUのTFLOPS](https://www.cpu-monkey.com/en/cpu-amd_ryzen_5_5625u) / [Real-ESRGANモデル一覧](https://github.com/xinntao/Real-ESRGAN/blob/master/docs/model_zoo.md)・[BSD-3](https://github.com/xinntao/Real-ESRGAN/blob/master/LICENSE) / [GPU処理の時間制限](https://learn.microsoft.com/windows-hardware/drivers/display/timeout-detection-and-recovery) / [Tauriのインストーラー](https://v2.tauri.app/distribute/windows-installer/) / [Chromium Local Storageの形式](https://cclgroupltd.com/post/chromium-session-storage-and-local-storage)
