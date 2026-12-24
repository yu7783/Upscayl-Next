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
同じ設定で再開すると、ワーカー数が違っても同じデータになります。
学習サンプルは、出典(`DATA/train` 直下のフォルダー)ごとにそのクリップ・画像数の平方根に比例した割合で選びます。
`evaluate.py` は各出典から均等にクリップを選んで出典ごとの値を出し、`all` はその単純平均です。
Ctrl+C(または SIGTERM)で止めると、実行中のステップを終えて保存します。もう一度 Ctrl+C を押すと、すぐに終了します。

| ファイル | 役割 |
| --- | --- |
| `sources.json` | 学習データの出典とライセンス |
| `prepare_data.py` | 取得して短い連続コマに切り出す |
| `model.py`、`degrade.py`、`train.py` | モデル、劣化、学習 |
| `evaluate.py`、`ncnn_export.py` | 評価、ncnn 形式への書き出し |
| `tests/` | `python -m unittest discover -s training/tests` |

## データについて
- 使うのは CC BY、CC0、パブリックドメインの素材だけです。非商用や研究限定のものは入れていません。
- `DATA/ATTRIBUTION.txt` に出典が書かれます。モデルを配布するときは `build/THIRD_PARTY_NOTICES.txt` にも載せてください。
- 普通のテレビアニメ(セル画調)に近い素材はほとんどありません。2D はベクター調と絵画調が中心です。
- 手本モデル(`--teacher`)は初期状態では使いません。RealESRGAN_x2plus は重みが BSD-3 ですが、研究限定のデータで学習されています。
