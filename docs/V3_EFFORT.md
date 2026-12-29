# Orca AutoのEffort

2026-12-29。Autoがどこまで手間をかけるかを4段階で選ぶ機能の、中身と根拠。
定義は`crates/upn-core/src/effort.rs`、画像の混ぜと補正は`mix.rs`、動画は`video/mixer.rs`。

## 決まっていること（ユーザーの指示、2026-12-29）

- 段階は**Low / Medium / High / XHigh**の4つ。選択欄の名前は日本語でも「Effort」
- **XHighは時間を度外視**する。変化が少なくても問題ない
- XHighを選んだときは、注意の文だけを出す:「注意: 時間は数倍程度に伸びますが、完成度はそこまで上がりません。」

## 段階と中身

初期値はMedium（Effortを入れる前と同じ動き。ファイル名と再開用の値も同じ）。
効くのはAuto（`orca-sr-auto-x2`）だけで、利用者がモデルを選んだときは何も変えない。

### 画像

内容は画像ごとに`content::look`で判定する。数字は混ぜる重み。「TTA」は回転と反転の8通りの平均。

| 内容 | Low | Medium | High | XHigh |
| --- | --- | --- | --- | --- |
| 写真 | lite | standard | standard | Highと同じ |
| イラスト | lite | digital-art | digital-art 50% + standard 50% | digital-art(TTA) 50% + standard 50% |
| 文字 | lite | lite | lite 50% + standard 50% | lite(TTA) 102/256 + standard 102/256 + digital-art 52/256 |
| 色の補正 | なし | なし | あり | あり |

lite = `upscayl-lite-4x`、standard = `upscayl-standard-4x`、digital-art = `digital-art-4x`。

### 動画

| 場面 | Medium（Lowも同じ） | High | XHigh |
| --- | --- | --- | --- |
| 描かれた場面（anime の割合0.6以上） | `orca-sr-core-x2` | core 75% + `realesr-animevideov3-x2` 25% | Highの両モデルを左右反転でも回して平均 |
| それ以外 | `orca-sr-core-x2` | core + 色の補正 | coreを左右反転でも回して平均 + 色の補正 |

画面の動画の欄にはLowを出さない（Mediumと同じになるため）。コマンドラインの`--effort low`は受け付ける。

## 混ぜ方と色の補正

**画像**
- 各モデルの結果を同じ大きさにしてから、重みを掛けて16ビットの和に足し、最後に丸める（重みの合計は256）。持つのは和と、今の結果1枚だけ
- 色の補正: `d = 入力 - 入力の大きさに縮めた結果（面積平均）`。dをsigma 1.0（入力の画素）でぼかし、バイキュービックで拡大して、**0.5倍**を結果に足す
- 出力が入力より小さいときは、入力を出力の大きさに縮めてから比べる（モアレを防ぐ）
- 利用者がTTAを入れていれば、全部のモデルにTTAを付ける。透過は今までと同じ扱い
- プレビューと部分プレビューも同じ処理を通る。内容は画像全体で判定する

**動画**
- 描かれた場面かは、場面の最初に決め、場面の中では変えない（ちらつきを防ぐ）
- 色の補正は描かれていない場面だけ。**ぼかさず**、面積平均で縮めた差の0.5倍を、左右の平均を取ったあとのコマ全体に足す。描かれた場面に足すと圧縮のノイズが戻るので付けない
- `realesr-animevideov3-x2`が使えないときは、一度だけ警告してcoreだけで続ける
- 外部の拡大プログラムやPythonで動かす動画は、混ぜも補正もしない。GIFのまま保存するGIFはMedium

**名前と時間予測**
- HighとXHighの結果は`orca-sr-auto-x2-high` / `-xhigh`の名前になる（一括処理は入力の名前だけなので、段階を変えても古い結果が残る）
- 時間予測は、回すモデルの時間の合計（TTAは8倍、左右反転は2倍）

## 測った結果

### 測り方
- 正解画像をバイキュービックで縮め、そのままか圧縮してから拡大し、正解と比べた。計算はPython（アプリの実装そのものを測った値ではない）
- 画像: 写真13、イラスト10、3D CG 8、文字5枚（長辺は960まで）。x2とx4、無劣化とJPEG q60
- 動画: 960x540まで、10コマのクリップ9本。x2。clean（無劣化）、typical（H.264 crf 23）、bad（crf 32）
- 表の値は基準との差で「PSNR(dB、+が良い) / GMSDx1000(-が良い) / |sharp-1|(-が良い)」。sharpは正解の輪郭の強さを1.0とした値
- 画像は一つおきに「調整用」と「確認用」に分けた

### 画像: 2つを混ぜるだけ（補正なし、基準はMedium、全部の条件）

| 内容 | 相手 | 差 |
| --- | --- | --- |
| 写真 | standard + lite | +0.45 / -3.1 / +0.070 |
| イラスト | digital-art + standard | +1.20 / -16.6 / +0.009 |
| 3D CG | standard + lite | +0.90 / -4.5 / -0.241 |
| 文字 | lite + standard | +0.69 / -8.8 / -0.001 |

写真はぼける（sharpが1から離れる）ので混ぜない。3D CGはアプリでは写真と判定されればstandard単独。

### 画像: 色の補正（sigma 1.0、強さ0.5。同じ組み合わせの補正なしとの差）

| 内容 | 調整用 | 確認用 |
| --- | --- | --- |
| 写真 | +0.74 / -4.2 / +0.000 | +0.87 / -6.2 / -0.004 |
| イラスト | +0.49 / -5.1 / -0.001 | +0.45 / -5.0 / +0.003 |
| 3D CG | +0.60 / -4.7 / +0.008 | +1.08 / -4.5 / -0.001 |
| 文字 | +0.19 / -4.4 / +0.001 | +0.16 / -2.0 / +0.005 |

- 強さを1.0にするとPSNRはさらに上がるが、JPEG入力の平らな所の色ムラが平均+40.6%増えた（0.5では+9.5%、悪い方から5%では+42.5%）。それで0.5にした

### 画像: XHigh（基準はHigh、x4のみ、全部）

| 内容 | 差 | 通常実行の回数 High → XHigh |
| --- | --- | --- |
| 写真 | Highと同じ中身 | 1 → 1 |
| イラスト | +0.38 / -4.3 / +0.038 | 2 → 9 |
| 文字 | +0.42 / -4.9 / +0.017 | 2 → 10 |

- イラストのXHighは、確認用だけだとsharpが+0.070で、事前に決めた基準（+0.05まで）を超えた。XHighは時間度外視という指示で、この組み合わせを入れている
- 文字は数値は良いが、見た目の差は小さい

### 動画: 映画の場面（Sintel、Tears of Steel、Big Buck Bunny。基準はcore単独）

| 方法 | clean | typical | bad | 全部の PSNR / GMSDx1000 / ちらつき / \|sharp-1\| |
| --- | --- | --- | --- | --- |
| High（core + 補正） | +1.31 | +0.62 | +0.04 | +0.65 / -3.5 / -2.8% / +0.011 |
| XHigh（左右反転 + 補正） | +1.58 | +0.67 | +0.05 | +0.77 / -3.6 / -3.8% / +0.033 |

clean、typical、badの列はPSNRの差。強く圧縮した映像では、補正の効果はほぼない。

### 動画: 描かれた映像（基準はcore単独、PSNRの差）

| クリップ | 方法 | clean | typical | bad | ちらつき typical / bad |
| --- | --- | --- | --- | --- | --- |
| セル画風2本 | High（25%混ぜ） | +0.08 | +0.44 | +0.53 | -10% / -9% |
| セル画風2本 | XHigh（+左右反転） | +0.26 | +0.55 | +0.59 | -11% / -10% |
| 漫画のパン | High | -0.14 | +0.19 | +0.20 | -3% / -3% |
| 漫画のパン | XHigh | +0.06 | +0.27 | +0.23 | -4% / -3% |

## 試して、採用しなかったもの

| 方法 | 理由 |
| --- | --- |
| 写真の単純な平均 | ぼける（2つの平均で\|sharp-1\|が+0.070、3つで+0.080） |
| 画素ごとの重み（局所） | イラストなどは数値が良いが、写真はぼける（\|sharp-1\| +0.097）。仕組みも重い |
| 画像の逆投影（差を全部、ぼかさず戻す） | 縮小画像がバイキュービックだと大きく効くが、JPEGでは小さくなる（写真+2.10 dBは無劣化を含む平均）。輪郭や圧縮のノイズも戻るので、ぼかした差の半分だけにした |
| 写真のTTA | PSNRは+0.80 dBだが、ぼける（\|sharp-1\| +0.189、x4）。時間は8倍 |
| 動画の50%混ぜ | 映画では無劣化が-1.62 dB（25%は-0.29 dB）。混ぜるのは描かれた場面の25%だけにした |

## 限界

- **試験の入力はバイキュービック縮小と、JPEG q60（動画はH.264）で作った。** これは色の補正に有利。ほかの縮め方では効果が小さかった（coreと4クリップ、補正0.5のPSNR差、無劣化 / typical）: バイキュービック +0.90 / +0.30、面積平均 +0.53 / +0.21、Lanczos +0.85 / +0.32、ぼけた入力 +0.37 / +0.12
- 描かれた動画の素材は、試験用に描いた2本と、漫画の1ページを動かした1本だけ。本物の2Dアニメでは未確認
- 漫画のパンはanimeの割合が0.31〜0.47で、アプリの基準0.6に届かない。アプリでは混ぜずに補正がかかる見込み（未確認）。セル画風の1本も、無劣化では0.55だった（判定はPythonに移した版で計算）
- GMSDは自分で実装したもの。ほかの実装の値とは比べられない
- **人の目での比較はしていない**（比較用の画像は`target/effort/*/sheets`など）
- 5625Uでの段階ごとの時間は[V3_HANDOVER.md](V3_HANDOVER.md)。イラストのHigh / XHighは未測定

## 試験の素材とライセンス

アプリには入れない。ダウンロードした素材は全部CC BY（一覧は`target/effort/material/LICENSES.md`）。

| 素材 | ライセンス | 表記 |
| --- | --- | --- |
| Tears of Steel | CC BY 3.0 | (CC) Blender Foundation, mango.blender.org |
| Sintel | CC BY 3.0 | (c) copyright Blender Foundation, durian.blender.org |
| Big Buck Bunny | CC BY 3.0 | (c) copyright Blender Foundation, www.bigbuckbunny.org |
| Pepper&Carrot | CC BY 4.0 | Pepper&Carrot by David Revoy, www.peppercarrot.com |

このほかに、scikit-imageに付属のサンプル画像（写真と文字。個々のライセンスは未確認）と、スクリプトで描いた絵、画面、セル画風の動画を使った。

## 実験のやり直し方

**スクリプトと素材は`target/effort`にあるだけで、Gitに入っていない。** `target/`を消すと失われる。
Python（numpy、OpenCV、Pillow、scikit-image、動画はPyTorch）と、リポジトリの`training/`を使う。
GPUを使う段は、1回の負荷を短く区切る。

1. 画像（`target/effort/pictures`）: `prep.py`（正解と入力）→ `run_models.py`（各モデル）→ `mix.py` → `report.py`。まとめて回すのは`run_all.sh`
2. 動画（`target/effort/video`）: `get.py`と`clips.py`（素材）、`cel.py`、`prep.py` → `infer.py`、`infer2.py` → `score.py` → `report.py`。`look.py`は内容の判定、`robust.py`は縮め方を変えた確認
3. XHigh（`target/effort/xhigh`）: `gen_tta.py`、`combine.py`、`pscore.py` → `preport.py`、`vscore.py` → `vreport.py`

## リリースノート用の文（未反映）

`RELEASE_NOTES_v3.0.0.md`は別の作業（ブランチ`docs/nc-models`）が変更中。統合のときに入れる。

> **Orca AutoにEffortを追加**: Low / Medium（初期値）/ High / XHigh。High以上は、内容に応じて複数のモデルを混ぜ、色を元の画像や映像に近づけます。
> XHighは時間が数倍程度に伸びますが、完成度はそこまで上がりません。

> **Effort for Orca Auto**: Low / Medium (default) / High / XHigh. From High on, it mixes models depending on the content and brings colors closer to the original.
> XHigh takes several times longer, but the result is only slightly better.
