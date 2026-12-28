# V3.0.0 引継書

2026-12-29時点。計画の全体は[V3_PLAN.md](V3_PLAN.md)、この文書は「今どこにいて、次に何をするか」。
**作業ブランチは`claude/loving-newton-y1apug`**（mainには未統合）。

## 決まっていること（ユーザーの指示）
- 速度目標は**内蔵GPUのみ**で、720p画像x2が10秒以内、720p 30秒映像x2が300秒以内。基準機はRyzen 5 5625U（Vega、7基）のWindowsノート
- エンジンはRust + Vulkanで自作。アプリはTauri 2 + Rustへ移行し、React画面は流用
- 新機能は即時プレビュー、自動モデル選択と時間予測、動画の差分処理、再生しながら確認の4つ
- 学習は**Google Colab**。有料枠の使用は許可済み。長い学習の前に、時間の見込みを伝える
- 目標に届かないときは、実測値を見せて相談してから進める
- プルリクエストは頼まれるまで作らない

## 今の状態

| 項目 | 状態 |
| --- | --- |
| 自作エンジン`crates/upn-engine` | アプリに組み込み済み |
| アプリ | Tauri 2 + Rustへ移行済み（`src-tauri`、`crates/upn-core`）。V2との対応は[V3_PARITY.md](V3_PARITY.md) |
| 新機能 | ライブプレビュー、画像の「自動」、時間予測、処理中の再生、差分処理を実装 |
| 動画用x2モデル | `models/orca-sr-core-x2`（40ch・8層）を同梱 |
| 専用モデル（Real、Anime） | 1回学習し、不採用（[training/README.md](../training/README.md)）。同梱しない。「Orca SR Auto」はCoreだけを使う |
| 画像用x2モデル | 同梱していない |
| 配布 | `scripts/package-windows.ps1`とワークフロー「Build for Windows」。3.0のダウンローダーは作らない |
| 版の番号 | `3.0.0-alpha.0`のまま |

## 計測結果（5625U、720p → 1440p、拡大処理のみ）

| モデル | 時間 | 目標 |
| --- | --- | --- |
| 動画 40ch・8層（採用） | 1コマ0.201秒。300秒の連続運転では熱で0.218→0.231秒 | 0.317秒以下 |
| 動画 48ch・8層 | 1コマ0.284秒 | 〃（余裕が少ない） |
| 今の動画用（animevideov3-x2） | 1コマ1.06秒 | 〃（届かない） |
| 画像 23段（x2plus型） | 起動直後6.9秒 | 9秒以下 |

- 採用モデルの速さは、同じ形の仕上げ前のモデルで測った値
- 復号・符号化・PNG保存を同時に行ったときの速さは未測定
- 操作がないとノートPCが自動でスリープし、計測が止まる。計測中は`SetThreadExecutionState(0x80000003)`で防ぐ

## 動画用x2モデルの画質
`orca-sr-core-x2`は、仕上げ学習の結果を元のモデルに50%混ぜたもの。未使用の映像16本で今の`animevideov3-x2`と比べた（圧縮はH.264 crf 23、強い圧縮はcrf 32）。`sharp`は元の映像の輪郭の強さを1.0とした値。

| 映像 | PSNR 今→新 | ちらつき 今→新 | sharp 今→新 |
| --- | --- | --- | --- |
| アニメ調、圧縮 | 26.8→27.5 | 2.15→2.05 | 0.83→0.75 |
| アニメ調、強い圧縮 | 24.7→24.9 | 2.69→2.67 | 0.68→0.55 |
| 実写、圧縮 | 26.4→27.0 | 11.4→11.0 | 0.53→0.58 |
| 実写、強い圧縮 | 23.6→23.9 | 15.1→15.0 | 0.37→0.34 |

- 実写は新しいモデルのほうが自然に見える
- **強く圧縮されたアニメ調は、今のモデルのほうがきれい**。新しいモデルは色のにじみが残る。今のモデルも選べるように残す
- 70%混ぜるとさらにくっきりするが、輪郭に薄い光のふちが出て、ちらつきが今のモデルを上回る条件がある
- 改善の候補: アニメ専用のモデルを分ける、48chにする、色のにじみを直す学習を強める

## 次にやること

### 1. リリースまで
[V3_RELEASE_CHECKLIST.md](V3_RELEASE_CHECKLIST.md)の順に進める。

### 2. 測っていないもの
- 5625Uで、720p 900コマの動画がファイル完成まで300秒以内か（拡大処理だけは1コマ約0.2秒）
- 5625Uで、画像1枚が10秒以内か（アプリ全体として）
- IntelのGPU

### 3. リリースのあとの候補
- エンジンの最適化: 3x3のWinograd、最近傍2倍と直後の畳み込みの統合
- 専用モデルの学習し直し（`training/README.md`の「1回目の結果」）
- 画像用x2モデル。RealESRGAN_x2plusは重みがBSD-3だが研究用途限定のデータで学習されているため、同梱はユーザーの判断
- V3_PLANの「3.1以降の候補」

### モデルを学習し直すとき
- 手順は`training/README.md`。Googleドライブの`upscayl-next-training/`に学習データ`data.tar`と結果がある
- **手本と学習データは、再配布に問題のないライセンスのものだけ**。Remacri、Ultrasharpなどの非商用モデルは手本にしない
- 書き出し形式は`crates/upn-engine/src/ncnn.rs`の読み込み処理に合わせてある（`training/ncnn_export.py`）

## 開発の手順

```sh
cargo test --release                                # 約2分。Vulkanドライバーが必要
cargo test --release -- --ignored                   # 720p全体。GPUなしだと約1分
cargo clippy --release --all-targets -- -D warnings # CIと同じ
cargo run --release -p upn-bench -- --quick
cargo run --release --example upscale -p upn-engine -- resources/models upscayl-lite-4x in.png out.png
```

- `upscayl-bin`との比較テストが動くのは**Linuxだけ**（Windowsでは何もせず合格になる）。Windowsで開発するときはWSLかCIで確認する
- シェーダーを変えたら`crates/upn-engine/shaders/compile.sh`を実行し、`spv/`も一緒にコミットする（bash、`glslang-tools`、`spirv-tools`が必要）。忘れると`shaders_are_up_to_date`が失敗する
- `scripts/package-bench.sh`はLinux用。Windowsでは`cargo build --release`でexeを作るか、CIの成果物を使う
- `UPN_FP32=1`、`UPN_PADDING=10`は`upscale`の例だけで使える調査用の環境変数

## 分かったこと
- 今の`animevideov3-x2`は内部でx4を計算し、半分に縮小している。x2でも速くならない
- 16ビットのまま長く足し続けると誤差が溜まる。入力4chごとに小計を作ると、誤差がncnn並みに下がった（`conv3x3.comp`）。この構造は崩さない
- 深いモデルではncnn自身も32ビットの結果から最大10/255ほどずれる。そのため、テストは32ビットの結果を正解とし、誤差がncnnの約2倍以内かで判定する
- ncnnは画像の端を鏡のように折り返して10px足している。自作エンジンも折り返しで、幅はモデルが見る範囲が32px以下ならその全部、超えるなら16px
- Windowsは約2秒応答しないGPU処理を強制終了する。`Tuning::macs_per_submit`で1回を約0.1秒に抑えている
- `Error::DeviceLost`（ドライバーのリセット）か`Error::Timeout`（60秒待っても終わらない）のあとは、その`Gpu`を使う処理がすべて同じエラーで失敗する。続けるには`Gpu`を開き直す。エラーが示す場所は「気づいた場所」で、原因とは限らない
- 時間切れのあとはGPUがまだ動いている可能性があるので、Vulkanの物をわざと破棄せずに残す（`gpu.rs`の`leaks`）。Vulkanの物を持つ型を増やすときは、その`Drop`でも確認する
- `upn-bench`は最初のGPUエラーで止まり、結果ファイルの`stopped`に場所を残す。PCごと固まったときは`running`に、動かしていた項目が残る。エラーはテストで擬似的に起こして確認しただけで、本物のリセットでは試していない
- GPUの型は`Rc`を使い、1つのスレッドに限定している。アプリではGPU専用スレッドを1本作る

## エンジンだけではできないこと（アプリ側で処理する）
- 透過（アルファは別に処理する）
- 3x3以外の畳み込みなど、未対応の層があると`Error::Unsupported`を返す。そのときは`upscayl-bin`に切り替える

## 必ず守ること
v2.1.2からの更新条件（ZIPの名前、ZIPは1つだけ、`resources/app.asar`という目印ファイル、`latest.yml`、`SHA256SUMS.txt`）は、V3_PLAN.mdの「v2からの更新」と[RELEASE_FILES.md](../RELEASE_FILES.md)を参照。守らないと、配布済みのアプリが更新できなくなる。
