# Upscayl-Next v2.1.2

A security and reliability update. Please update. 安全性と信頼性を高める更新です。更新をおすすめします。

> **2.1.1 以前をアンインストールする前にお読みください:** `Upscayl-Next-Setup-….exe` で入れた 2.1.1 以前の版は、アンインストールするとインストール先のフォルダーを丸ごと削除します。そのフォルダーにほかのファイルがある場合は、先に v2.1.2 へ更新するか、ファイルを別の場所へ移してください。
>
> **Before uninstalling v2.1.1 or older:** versions installed with `Upscayl-Next-Setup-….exe` delete their whole folder when they are uninstalled. If you keep other files in it, update to v2.1.2 or move the files first.

## 日本語

### 安全性

- アンインストールで消えるのは、アプリが入れたファイルだけになりました。ほかのファイルがあるフォルダーを選ぶと、その中に専用のフォルダーを作ります。
- ニュースの内容がプログラムとして実行される可能性をなくしました。
- 開いたファイルと同じフォルダーにある、偽のプログラムを起動しないようにしました。
- 更新ファイルは、展開の直前に毎回検証します。更新に失敗したときは、元の版に戻ります。
- AI バックエンドは、管理者権限を使わずに導入します。

### 動画

- 停止するタイミングによって、続きから再開できなくなる問題を修正しました。
- 再開したときに、同じ名前の完成した動画を上書きする問題を修正しました。
- GPU が対応しない大きさの動画は、CPU でのエンコードに自動で切り替えます。
- HD 動画の色がずれる問題を修正しました。HDR 動画は、FFmpeg が対応していれば SDR に変換します。
- 途中で失敗した動画が、出力フォルダーに残らないようにしました。

### 画像・一括処理

- 名前が似た画像を一括処理すると、片方の結果が失われることがある問題を修正しました。
- 同じ名前の別の画像に、前の画像の結果が表示される問題を修正しました。別の画像の結果は `(1)` のような番号付きの名前で保存します。
- 名前に `%20` などを含むファイルと、ドライブ直下の画像を正しく扱います。
- 16bit グレースケール画像が、AI バックエンドのモデルで真っ白になる問題を修正しました。
- 処理中は、画像の差し替えやモードの切り替えができません。モデル比較では、最後まで停止ボタンを使えます。
- キューで一部が失敗したときは、警告を表示します。
- コマンドラインは、すべての工程が成功したときだけ結果を保存します。値の抜けたオプションはエラーになります。

### AI バックエンドを使っている方へ

- `Upscayl-Next-Setup-….exe` で入れた場合、AI バックエンドは更新のときに入れ直しが必要です。スタートメニューの「Upscayl-Next - Set up AI backend」から実行できます。
- SUPIR は、環境変数 `UPSCAYL_SUPIR_REPO` で指定したフォルダーか `native/SUPIR` からだけ読み込みます。

## English

### Security

- Uninstalling only removes the files that the app installed. If you choose a folder with other files in it, the app gets a folder of its own inside.
- The content of the news can no longer run as code.
- The app no longer starts a planted program that lies next to an opened file.
- Updates are verified every time right before they are unpacked. If an update fails, the previous version is restored.
- The AI backend is installed without administrator rights.

### Video

- Stopping at a certain moment no longer makes a video impossible to resume.
- Resuming no longer replaces a finished video of the same name.
- Videos that are too large for the GPU encoder are encoded on the CPU instead.
- Colours of HD videos are correct now. HDR videos are converted to SDR if FFmpeg supports it.
- A failed video no longer leaves an incomplete file in the output folder.

### Images and batches

- Batches with similar file names no longer lose a result.
- Another image of the same name no longer gets the earlier result. It is saved under a numbered name such as `(1)`.
- Files with names such as `a%20b.png` and images directly on a drive work correctly.
- 16-bit greyscale images no longer turn white with models of the AI backend.
- The input and the mode cannot be changed while a job is running. The Stop button stays available during a model comparison.
- The queue shows a warning when part of a job failed.
- The command line only saves results when every step succeeded, and reports options without a value.

### If you use the AI backend

- If you installed with `Upscayl-Next-Setup-….exe`, the AI backend has to be set up again after the update: run "Upscayl-Next - Set up AI backend" from the Start menu.
- SUPIR is only loaded from the folder in `UPSCAYL_SUPIR_REPO` or from `native/SUPIR`.

**Updating from v2.0.2 or older:** these versions still use the old updater, so install v2.1.2 with the installer into the same folder. / **v2.0.2 以前から更新する場合:** 古い更新機能が使われるため、インストーラーで同じフォルダーに入れてください。v2.0.3 からはアプリ内で更新できます。
