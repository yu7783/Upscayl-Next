# Upscayl-Next v2.0.2

Fixes for the installer window, the optional AI backend and RIFE. インストーラー画面、AIバックエンド、RIFE の修正版です。

## 日本語

- インストール中の画面で、項目名が縦に潰れて重なる問題を修正しました。
- 設定画面で「戻る」「インストール」ボタンが切れる問題を修正しました。
- 日本語などを選んでも、インストール中の説明が英語になる問題を修正しました。
- AIバックエンド: 途中で失敗したとき（空き容量不足など）に、そのまま続けずエラーを表示します。GPU 版の PyTorch の代わりに CPU 版が入ることがありました。
- AIバックエンド: 必要な空き容量の案内を実際の量に直し、GFPGAN モデルのダウンロードを速くしました。
- 顔補正: 補助モデルを起動元のフォルダーではなく `~/.cache/upscayl-next` に保存します。アンインストール後に残ったり、書き込めない場所で失敗したりしていました。
- 動画: `rife-ncnn-vulkan` に v4 モデルを指定するようにしました。既定のモデルはフレーム数の指定に対応せず、エラーになっていました。

## English

- The item labels on the installing screen no longer collapse into overlapping vertical text.
- The Back and Install buttons on the options screen are no longer cut off.
- The status text while installing now follows the selected language.
- AI backend: a failed step (for example a full disk) is reported instead of being ignored. The CPU build of PyTorch could end up installed in place of the GPU build.
- AI backend: the stated disk space matches what is needed, and the GFPGAN model downloads faster.
- Face restoration: its helper models are stored in `~/.cache/upscayl-next` instead of the folder the app was started from, where they could be left behind or fail to be written.
- Video: `rife-ncnn-vulkan` is now called with a v4 model. Its default model does not support a custom frame count and exited with an error.

**If you use v2.0.0 or older:** its uninstaller deletes the whole installation folder. Move your own files out of it first, then install v2.0.2 into the same folder.
