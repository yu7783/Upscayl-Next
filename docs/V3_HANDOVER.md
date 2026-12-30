# V3.0.0 引継書

2026-12-30時点。計画の全体は[V3_PLAN.md](V3_PLAN.md)、この文書は「今どこにいて、次に何をするか」。
**作業ブランチは`claude/gracious-franklin-6i34xa`**（`claude/loving-newton-y1apug`の続き。mainには未統合）。

## 決まっていること（ユーザーの指示）
- 速度目標は**内蔵GPUのみ**で、720p画像x2が10秒以内、720p 30秒映像x2が300秒以内。基準機はRyzen 5 5625U（Vega、7基）のWindowsノート
- エンジンはRust + Vulkanで自作。アプリはTauri 2 + Rustへ移行し、React画面は流用
- 新機能は即時プレビュー、自動モデル選択と時間予測、動画の差分処理、再生しながら確認の4つ
- 学習は**Google Colab**。有料枠の使用は許可済み。長い学習の前に、時間の見込みを伝える
- 目標に届かないときは、実測値を見せて相談してから進める
- プルリクエストは頼まれるまで作らない。mainへの統合、タグ、公開はユーザーが行う
- 画像の標準モデルとイラスト向けモデルが10秒を超える件は、**今の速度のままでよい**（2026-12-29、実測値を見せて確認済み）
- **「Orca Auto」にEffortを追加する**。複数のモデルを回し、混ぜるところまで自動にする（2026-12-29の依頼）。段階は**Low・Medium・High・XHighの4つで固定**（2026-12-30）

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
| 版の番号 | `3.0.0`（未公開。タグなし） |
| `cab7a5f`のGitHub上の試験 | 「Engine」（run 52402988771）と「Build for Windows」（run 52402987338）が全部合格。Setupの更新・巻き戻し・削除・新規導入を含む。成果物は`windows-build` |
| Orca AutoのEffort | 画像に実装。実機での時間と見た目は未確認 |
| 処理中のスリープ防止 | 実装（`crates/upn-core/src/awake.rs`）。プレビュー以外の全部の処理が対象で、画面は消えてよい。Windowsの実機では未確認。処理中に管理者で`powercfg /requests`を実行すると、SYSTEMの欄に「Upscayl-Next is working」が出るはず |

## 計測結果（5625U、720p → 1440p、拡大処理のみ）

| モデル | 時間 | 目標 |
| --- | --- | --- |
| 動画 40ch・8層（採用） | 1コマ0.201秒。300秒の連続運転では熱で0.218→0.231秒 | 0.317秒以下 |
| 動画 48ch・8層 | 1コマ0.284秒 | 〃（余裕が少ない） |
| 今の動画用（animevideov3-x2） | 1コマ1.06秒 | 〃（届かない） |
| 画像 23段（x2plus型） | 起動直後6.9秒 | 9秒以下 |

- 採用モデルの速さは、同じ形の仕上げ前のモデルで測った値
- 操作がないとノートPCが自動でスリープし、計測が止まる。計測中は`SetThreadExecutionState(0x80000003)`で防ぐ

### アプリ全体の時間（5625U、ファイル完成まで、2026-12-29）

3.0.0-alpha.0のexe（`cab7a5f`より前のビルド）のコマンドラインで測定。動画の符号化はソフトウェア（libx264）。

| 内容 | 時間 | 目標 |
| --- | --- | --- |
| 720p・900コマ・音声付きの動画 x2（`orca-sr-core-x2`） | **231.5秒**。先に測った1回は204.5秒（待機状態と一部重なった） | 300秒以内。達成 |
| 720p画像 x2: `orca-sr-core-x2` | 1.0秒 | 10秒以内。達成 |
| 720p画像 x2: `upscayl-lite-4x` | 1回目4.1秒、2回目3.0秒 | 達成 |
| 720p画像 x2: `digital-art-4x` | 21.2秒（2回とも） | 届かない。了承済み |
| 720p画像 x2: `upscayl-standard-4x` | 1回目65.5秒、2回目58.4秒 | 届かない。了承済み |

- 届かない2つは内部で4倍に拡大してから縮めるため、x2でも速くならない
- 画像の「自動」は、Mediumのとき、写真で`upscayl-standard-4x`、イラストで`digital-art-4x`、文字で`upscayl-lite-4x`を選ぶ

## Orca AutoのEffort
段階ごとに動くモデルは[V3_ARCHITECTURE.md](V3_ARCHITECTURE.md)の「Automatic model」、コードは`crates/upn-core/src/effort.rs`。

4倍拡大、圧縮なしでの実験結果（CPUのncnnとPythonで測定。写真5枚、アニメ7枚の平均。`輪郭`は元の画像を1.0とした強さ）:

| 段階 | 写真 PSNR / 輪郭 | アニメ PSNR / 輪郭 |
| --- | --- | --- |
| 前の「自動」（補正なし） | 23.21 / 0.88 | 23.62 / 0.87 |
| Low | 25.83 / 0.56 | 26.50 / 0.72 |
| Medium | 24.40 / 0.88 | 24.69 / 0.88 |
| High | 25.99 / 0.61 | 26.38 / 0.69 |
| XHigh | 26.60 / 0.48 | 26.73 / 0.56 |

- 段階を上げると元の絵に近づき、輪郭はやわらかくなる。LowはPSNRでMediumを上回るが、輪郭が弱い
- アニメの7枚のうち4枚は、Orcaの学習に使った作品（Sol Levante）なので、Orcaに有利な数字
- XHighは8通りの反転の平均も試したが、時間が8倍になるのに、3つ目のモデルを足すより伸びが小さかった
- 動画では旧アニメモデルを25%混ぜると19場面×圧縮2種類の全部でPSNRとちらつきが良くなった。ただし見た目の差はほとんど分からず、時間は約6倍（計算値）なので入れていない
- 部分テスト（ROI）は、切り出した位置によってJPEGのマス目を見落とすことがある。そのとき、文字とイラストは全体の結果とわずかに違う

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

### 1. Effortの実機確認
実装は済んでいる（上の「Orca AutoのEffort」）。残りは次の2つ。

- 5625Uで、720p画像の4段階の時間と見た目を確かめる。ここまでの速度は、モデルごとの実測からの計算
- GitHubの「Engine」と「Build for Windows」をもう一度合格させる

### 2. リリースまで
[V3_RELEASE_CHECKLIST.md](V3_RELEASE_CHECKLIST.md)の順に進める。Effortを入れたら、4番の試験をやり直す。

### 3. 測っていないもの
- 5625Uで、ハードウェア符号化を使った動画の時間
- IntelのGPU

### 4. リリースのあとの候補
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

### ノートPC（5625U）での測り方
- `ssh my-laptop`。無線が切れやすいので、測定は向こう側で切り離して動かし、記録を後から取る。例は`target/lap/go3.sh`、`go2.ps1`、`again.ps1`（Gitの対象外）
- ユーザー名に空白がある。コマンドに絶対パスを書くと途中で切れるので、相対パスと作業フォルダーの指定を使う
- 電源接続中も5分でスリープする設定。測定の間だけ`powercfg /change standby-timeout-ac 0`にし、終わったら5に戻す（ユーザーの許可済み。今は5に戻してある）
- ノートPCの`upn-bench-v3\video\`に、測定用のアプリ`app3`、`clip.mp4`、FFmpegがある

### 開発用PCでの注意
- 本物のV2が入っている。Setup、アンインストーラー、レジストリや本物の`%APPDATA%\Upscayl-Next`への書き込みは試さない。試験は`UPN_DATA_DIR`を指定して行い、Setupの試験はGitHubのランナーで行う
- GPUに20秒を超える連続負荷をかけない
- 2026-12-29の早朝からPowerShellが応答しないことがあった（原因不明）。再起動をすすめる予定
- `media/`は以前からある未追跡のフォルダー。コミットしない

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
