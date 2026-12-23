# 動画用 x2 モデルの学習

`train_video_x2.ipynb` を Google Colab で開き、ランタイムを GPU にして上から順に実行します。
切断されたら、もう一度すべて実行すれば続きから再開します。
このフォルダーが `claude/loving-newton-y1apug` ブランチとして GitHub にあることが前提です。

手元で動かす場合(Python、ffmpeg、`requirements.txt`、データ準備には requests と pyarrow が必要):

```sh
python training/prepare_data.py --out DATA --limit-mb 6000
python training/train.py --data DATA --out OUT --ch 40 --depth 8 --iters 200000
python training/evaluate.py --data DATA --out OUT/eval OUT/last.pt
python training/ncnn_export.py OUT/last.pt OUT/video-x2
```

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
