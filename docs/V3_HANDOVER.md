# V3.0.0 引継書

2026-12-23時点。計画の全体は[V3_PLAN.md](V3_PLAN.md)、この文書は「今どこにいて、次に何をするか」。
**作業ブランチは`claude/loving-newton-y1apug`**（mainには未統合、プルリクエストなし）。

## 決まっていること（ユーザーの指示）
- 速度目標は**内蔵GPUのみ**で、720p画像x2が10秒以内、720p 30秒映像x2が300秒以内。基準機はRyzen 5 5625U（Vega、7基）のWindowsノート
- エンジンはRust + Vulkanで自作。アプリはTauri 2 + Rustへ移行し、React画面は流用
- 新機能は即時プレビュー、自動モデル選択と時間予測、動画の差分処理、再生しながら確認の4つ
- 学習は**Google Colab**。まず無料枠。有料プランが必要になりそうなら、先にユーザーへ相談する
- 目標に届かないときは、実測値を見せて相談してから進める
- プルリクエストは頼まれるまで作らない

## 今の状態

| 項目 | 状態 |
| --- | --- |
| 自作エンジン`crates/upn-engine` | 同梱モデル10種がすべて動作。テスト21件合格 |
| 計測ツール`crates/upn-bench` | 完成。Windows用ZIPはCIの成果物から取得できる |
| CI（`.github/workflows/engine.yml`） | 合格。Windowsでは起動とエラー表示だけを確認（ランナーにGPUがない） |
| **5625Uでの計測** | **未実施。実物のGPUではまだ一度も動かしていない** |
| x2専用モデル、学習、動画処理、Tauri | 未着手 |
| 今のアプリ（v2.1.2） | 変更なし。新エンジンは使っていない |

## 次にやること

### 1. 5625Uで計測する（最優先）
CIの成果物を取得する。

```sh
gh run list --workflow engine.yml --branch claude/loving-newton-y1apug --status success --limit 1
gh run download <run-id> -n upn-bench
```

ZIPの中のZIPではなく、`upn-bench-3.0.0-alpha.0-windows.zip`がそのまま入っている。ノートPCで全部展開し、**電源につないで**`upn-bench.exe`を実行する。結果は同じフォルダーの`upn-bench-result.json`。項目ごとに保存されるので、途中で止まっても残る。

- SSHから実行するときは`--no-pause`を付ける。まず`--quick`で、GPU名が`AMD Radeon`になるか確かめる
- **SSHのセッションではGPUが見えない可能性がある**（未確認）。その場合は、ログオン中のユーザーの画面で動かす。ユーザーにダブルクリックを頼むのが確実
- `--quick`の数値は小さい画像のものなので、目標と比べない

### 2. 結果を読んで決める

| JSONの項目 | 見ること |
| --- | --- |
| `gpus` | `fp16`、`subgroup_size`、`heaps`。`cooperative_matrix`は非対応の見込み |
| `peak_tflops` | 仕様上の上限はFP16で約2.9〜3.2。大きく低ければ、電源設定か熱を疑う |
| `tuning` | 速い`shader`と`group`。`_packed`が速ければ重みの読み込みが律速 |
| `models`（video） | `last_seconds`が**0.317秒以下**で最大のch数を、学習するモデルにする。余裕を2割ほど見る |
| `models`（picture） | `first_seconds`が**9秒以下**なら、23段のRealESRGAN_x2plusをそのまま使える |
| `baseline` | v2.1.2のエンジンの時間。何倍速くなったかの基準 |

`models`の時間は拡大処理だけで、復号・符号化・PNG保存は含まない。

### 3. エンジンの最適化（段階1の残り）
今の畳み込みは直接計算だけ。効果が大きそうな順の候補:
1. 3x3のWinograd（F(2,3)かF(4,3)）。16ビットでは誤差が増えるので、必ず精度テストを通す
2. 最近傍2倍の拡大と直後の畳み込みの統合
3. パイプラインキャッシュのディスク保存（起動直後の時間を短縮）
4. `Plan::load`と`Plan::store`は毎回GPUの完了を待つ。動画では前後のコマと重ねて実行する

### 4. x2モデル（段階2）
- **画像**: `RealESRGAN_x2plus.pth`（BSD-3）をncnn形式に変換する。グラフの形は`synthetic::rrdb_x2(23)`と同じにする
- **動画**: 形は`synthetic::compact(ch, 8, 2)`と同じ。全体の構成は、畳み込み→（PReLU→畳み込み）x8→PReLU→畳み込み(12ch)→PixelShuffle(2)→最近傍2倍の入力を加算
- 学習コードは`training/`に置く。途中経過はGoogleドライブに保存し、切断されても再開できるようにする
- **手本と学習データは、再配布に問題のないライセンスのものだけ**。Remacri、Ultrasharpなどの非商用モデルは手本にしない
- 書き出し形式は`crates/upn-engine/src/ncnn.rs`の読み込み処理に合わせる。畳み込みは、タグ`0x01306B47` + FP16の重み（4バイト境界まで詰める）+ FP32のバイアス。PReLUはタグなしのFP32。`PixelUnshuffle`は独自の層名（`0=倍率`）で、順序はPyTorchと同じ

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
- GPUの型は`Rc`を使い、1つのスレッドに限定している。アプリではGPU専用スレッドを1本作る

## まだできないこと
- 透過は不透明で出力される（アプリへの組み込み時に別途処理する）
- 3x3以外の畳み込みなど、未対応の層があると`Error::Unsupported`を返す。呼び出し側で`upscayl-bin`に切り替える想定
- ファイルの読み書き、進捗表示、CLIはまだない

## 移行時に必ず守ること
v2.1.2からの更新条件（ZIPの名前、`resources/app.asar`という目印ファイル、`latest.yml`）は、V3_PLAN.mdの「v2からの更新」を参照。守らないと、配布済みのアプリが更新できなくなる。
