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
`models/upn-video-x2` は 40ch・8 層で、20 万ステップの学習のあと、上の設定の仕上げ学習を `--iters 30000` で行い、割合 0.5 で混ぜたものです。
仕上げ学習の時間は、30000 ステップで A100 が約 30 分、60000 ステップで L4 が約 2.1 時間でした。
`--gan-weight 0.05` も 5000 ステップまで試しましたが、きれいな入力で `sharp` が 1.1 を超えたため、0.01 を選びました。

## データについて
- 使うのは CC BY、CC0、パブリックドメインの素材だけです。非商用や研究限定のものは入れていません。
- `DATA/ATTRIBUTION.txt` に出典が書かれます。モデルを配布するときは `build/THIRD_PARTY_NOTICES.txt` にも載せてください。
- 普通のテレビアニメ(セル画調)に近い素材はほとんどありません。2D はベクター調と絵画調が中心です。
- 手本モデル(`--teacher`)は初期状態では使いません。RealESRGAN_x2plus は重みが BSD-3 ですが、研究限定のデータで学習されています。
