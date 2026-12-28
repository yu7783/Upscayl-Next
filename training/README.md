# 動画用 x2 モデルの学習

`train_video_x2.ipynb` を Google Colab で開いて、次の順に実行します。

1. ランタイムを CPU にして、すべて実行する。学習データを準備して Google ドライブの
   `upscayl-next-training/data.tar` に保存し、そこで止まります(コンピューティング ユニットは使いません)。
2. ランタイムを GPU に変更して、もう一度すべて実行する。`data.tar` を展開して学習します。

ランタイムのタイプを変えるとローカルディスクは消えますが、データはドライブに残ります。
`data.tar` は数百 MB〜数 GB で、どのモデルの大きさでも共通です。作り直すときは削除してから実行します。
切断されたら、もう一度すべて実行すれば続きから再開します。
無料と有料のどちらの GPU でも使えます。有料の場合は、終了時に保存して接続を自動で解除します。
このフォルダーが `claude/loving-newton-y1apug` ブランチとして GitHub にあることが前提です。

手元で動かす場合(Python、ffmpeg、`requirements.txt`、データ準備には requests と pyarrow が必要):

```sh
python training/prepare_data.py --out DATA --limit-mb 6000
python training/train.py --data DATA --benchmark 60   # 速度と予想時間だけを調べる
python training/train.py --data DATA --out OUT --ch 40 --depth 8 --iters 200000
python training/evaluate.py --data DATA --out OUT/eval OUT/last.pt
python training/ncnn_export.py OUT/last.pt OUT/video-x2
```

劣化(ぼかし、縮小、ノイズ、JPEG、H.264)は DataLoader のワーカー(`--workers`、初期値は CPU の数から決定)が
先に作るので、GPU は学習だけをします。`log.jsonl` の `data_wait_ms`、`gpu_ms`、`wait_share` でデータ待ちがわかります。
`--raw-cache FOLDER` を付けると、学習の前に PNG を非圧縮で一度だけ展開して、ワーカーは切り出す部分だけを読みます(サンプルは同じで、空き容量が足りなければ使いません)。
同じ設定で再開すると、ワーカー数が違っても同じデータになります(Linux 版の x264 は、ごくまれにわずかに違う圧縮結果を出します)。
学習サンプルは、出典(`DATA/train` 直下のフォルダー)ごとにそのクリップ・画像数の平方根に比例した割合で選びます。
`evaluate.py` は各出典から均等にクリップを選んで出典ごとの値を出し、`all` はその単純平均です。
Ctrl+C(または SIGTERM)で止めると、実行中のステップを終えて保存します。もう一度 Ctrl+C を押すと、すぐに終了します。

| ファイル | 役割 |
| --- | --- |
| `sources.json` | 学習データの出典とライセンス |
| `prepare_data.py` | 取得して短い連続コマに切り出す |
| `model.py`、`degrade.py`、`train.py` | モデル、劣化、学習 |
| `evaluate.py`、`ncnn_export.py` | 評価、ncnn 形式への書き出し |
| `colab_job.py`、`sharpen_video_x2.ipynb`、`blend.py`、`gan.py` | 仕上げ学習 |
| `family.py`、`family_video_x2.ipynb`、`degrade_members.py`、`evaluate_family.py`、`ncnn_model.py` | Orca SR の専用モデル(下の節) |
| `tests/` | `python -m pytest training/tests`(pytest が必要) |

## 仕上げ学習(線をくっきりさせる)

`sharpen_video_x2.ipynb` は、学習済みのモデル(`last.pt`)を出発点にして、線がくっきりする方向へ追加で学習します。
先に `train_video_x2.ipynb` を終えて、ドライブに元のモデルと `data.tar` がある状態で使います。
学習は `colab_job.py` がノートのセルとは別に実行し、混合、評価、書き出し、接続の解除まで行います。

手元で動かす場合:

```sh
python training/train.py --data DATA --out SHARP --init OUT/last.pt --iters 60000 --lr 1e-4 \
    --target-sharpen 0.5 --gan-weight 0.01 --feature-weight 1 --damage strong
python training/blend.py OUT/last.pt SHARP/last.pt --share 0.5 --out SHARP/blends/share-0.5.pt
python training/evaluate.py --data DATA --out SHARP/eval OUT/last.pt SHARP/blends/share-0.5.pt SHARP/last.pt
```

### 強さの選び方
仕上げ後のモデルは線が強くなる代わりに、元に無い模様、輪郭のふちどり、ノイズの強調が出ることがあります。
`blend.py` の `--share` は仕上げ後のモデルの割合で、0 に近いほど元のモデル、1 に近いほどくっきりします。
ジョブは 0.3、0.5、0.7 を自動で作ります。`eval` の 3 枚の画像と表を見比べて選び、`export` の同じ名前のファイルを使います。

- 入力は 3 段階です。`clean` は縮小だけ、`typical` は H.264 crf 23、`bad` は crf 32 です。
  ふだんの動画に近い `typical` を中心に見て、`bad` で圧縮ノイズが目立たないか確認します。
- `sharp` は輪郭の強さを元の映像と比べた値です。1.0 で元と同じ、それより小さいとぼけ、大きいと強調しすぎかノイズです。
  大きいほど良いわけではありません。
- くっきりさせると PSNR と SSIM はふつう少し下がります。flicker が大きく増えるものは、動画ではちらつくので避けます。
- 迷ったら弱いほう(割合が小さいほう)を選びます。

### 採用したモデル
`models/orca-sr-core-x2`(旧名 `upn-video-x2`)は 40ch・8 層で、20 万ステップの学習のあと、上の設定の仕上げ学習を `--iters 30000` で行い、割合 0.5 で混ぜたものです。
仕上げ学習の時間は、30000 ステップで A100 が約 30 分、60000 ステップで L4 が約 2.1 時間でした。
`--gan-weight 0.05` も 5000 ステップまで試しましたが、きれいな入力で `sharp` が 1.1 を超えたため、0.01 を選びました。

## Orca SR: 専用モデル

同じ形(40ch・8層)のモデルの集まりです。形が同じなので、アプリは実行中に重みを混ぜて使えます(速度は変わりません)。

| 名前 | 対象 | 状態 |
| --- | --- | --- |
| `orca-sr-core-x2` | 汎用(旧名 `upn-video-x2`) | 完成。学習し直さない |
| `orca-sr-anime-x2` | 線画、平塗り、強い圧縮、4:2:0 の色のにじみ | 1回目は不採用 |
| `orca-sr-real-x2` | 実写の質感、粒子、顔、圧縮 | 1回目は不採用 |

専用モデルはcore の重みから追加学習します。Colab では `family_video_x2.ipynb` を「すべて実行」します。
手元では次のとおりです(`--core` は `.param`/`.bin` を除いたパスか `.pt` で、どちらの名前でも指定できます)。

```sh
python training/family.py train anime --data DATA --core models/orca-sr-core-x2 --out OUT
python training/evaluate_family.py --data DATA --out OUT/eval --core models/orca-sr-core-x2 \
    --member anime=OUT/anime/last.pt --member real=OUT/real/last.pt --export OUT/export
```

- 劣化は `degrade_members.py`。anime は H.264、H.265、VP9、MPEG-2(二重圧縮あり)、色のにじみとずれ、
  バンディング、リンギング。real は H.264 など、ノイズ、粒子です。
- サンプルの 30% は core と同じ配分・同じ劣化(`--general-share`)で、得意分野の外で壊れないようにします。
- 損失は仕上げ学習と同じものを弱めにし、anime には色の誤差(`--chroma-weight`)を足します。設定は `family.py`。
- `sol_levante` と `seder_masochism` は 5 本に 1 本を学習に使わず、評価に使います(`--holdout`)。

### 素材の量(`data.tar` の train、2026-12-28 に数えた値)

| 分野 | 出典(クリップ数) |
| --- | --- |
| アニメ調 | sol_levante 101、seder_masochism 80(2D)、big_buck_bunny 50、sintel 80、elephants_dream 30(3DCG) |
| 実写 | pd12m 2003(静止画)、reds 201、tears_of_steel 80、meridian 36、nocturne 25、sparks 24 |
| 評価専用(val) | sita 20、reds_val 30、pd12m_val 100 |

実写は足りています。アニメ調の 2D は 2 作品だけで、テレビアニメのセル画調はほぼ Sol Levante の 4 分だけです。

### 時間の目安(Colab。A100 は実測で約43分+準備約4分、L4 は未測定)
1 モデル 20,000 ステップは、仕上げ学習の実測(A100 17.5、L4 7.9 ステップ/秒)から A100 約 19 分、L4 約 42 分です。
展開、評価などを足すと 2 モデルで A100 約 55 分、L4 約 100 分の見込みです。専用の劣化は CPU を
約 2 倍使うので、ノートの速度確認で `waiting for data` を確かめてください。

### 1回目の結果(2026-12-29、A100、2モデルの学習と評価で約43分)

どちらも不採用です。自分の分野の圧縮入力の平均を core と比べた値です(ちらつきは小さいほど良い)。

| モデル | PSNR | 輪郭の強さ | 色のにじみ | ちらつき |
| --- | --- | --- | --- | --- |
| anime 100% | -0.39 dB | +12.0% | +1.1% | +2.2% |
| anime 25% | -0.05 dB | +1.8% | -0.3% | +0.1% |
| real 100% | -0.35 dB | +0.3% | -0.3% | +3.3% |
| real 25% | -0.06 dB | -0.8% | -0.5% | +0.5% |

混ぜる割合を増やすほど PSNR が下がり、25% でも core に勝てません。考えられる原因(未検証)は、core がすでに
仕上げ学習(GAN と輪郭強調)を含むのに、同じ種類の損失を重ねたことです。次に試すなら `--gan-weight 0`、
`--feature-weight 0`、`--target-sharpen 0` にします。全部の値はドライブの `orca-sr/eval/table.md` にあります。

### 採用の基準
`evaluate_family.py` が、自分の分野の圧縮入力の平均で core と比べます。
**自分の分野で core に勝ち(PSNR +0.1 dB か色のにじみ -3%)、ちらつきが増えない**ものだけを出荷します
(flicker は平均 +0.5%、どの圧縮でも +2% まで。PSNR、SSIM、輪郭の強さ、にじみも悪化させない。詳しい値はファイルの先頭)。
混ぜる割合は 0.25、0.5、0.75、1.0 を調べ、合格した中で選びます。`export/orca-sr-*-x2` はその割合で混ぜた後の重み、
`export/unmixed/` は混ぜる前の重みです。不合格のモデルは出荷しません。旧モデル `realesr-animevideov3-x2` の値も表に並べます。
`anime+real-0.5` の行で、2 つを直接混ぜたときに品質が落ちないかも確認します。

素材の注意: アニメ調の学習素材は実質 2 作品(Sol Levante 約 80 クリップ、Seder-Masochism 約 64 クリップ)と 3DCG だけです。
専用モデルが合格しない場合は、素材の追加が先です。

## データについて
- 使うのは CC BY、CC0、パブリックドメインの素材だけです。非商用や研究限定のものは入れていません。
- `DATA/ATTRIBUTION.txt` に出典が書かれます。モデルを配布するときは `build/THIRD_PARTY_NOTICES.txt` にも載せてください。
- 普通のテレビアニメ(セル画調)に近い素材はほとんどありません。2D はベクター調と絵画調が中心です。
- 手本モデル(`--teacher`)は初期状態では使いません。RealESRGAN_x2plus は重みが BSD-3 ですが、研究限定のデータで学習されています。
