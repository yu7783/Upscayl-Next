# Upscayl-Next v2.0.3

A review of the whole app: a new auto update and many bug fixes. アプリ全体を見直し、自動アップデートを作り直して多くの不具合を修正しました。

## 日本語

**自動アップデート**
- 推奨インストーラーで入れたアプリを、同じフォルダーのまま更新するようにしました。これまでは `Setup.exe` が別の場所にもう1つアプリを入れていました。
- ダウンロードした更新は SHA-256 で検証します。更新に失敗したときは、自動で元のバージョンに戻します。
- 更新の案内を日本語にしました。処理中は案内を出さず、終わるまで待ちます。

**画像**
- 画像や動画のドラッグ＆ドロップが動かない問題を修正しました。
- スマートフォンで撮った縦向きの写真が、横倒しで保存される問題と、範囲指定がずれる問題を修正しました。
- 停止や失敗のときに書きかけの画像が残り、次回それが完成品として使われる問題を修正しました。
- ダブルアップスケールの結果が、通常の結果として再利用される問題を修正しました（ファイル名が `4x2` になります）。
- 縦長の画像でレンズ表示がずれる問題を修正しました。
- ファイル選択をキャンセルしても、選択中の画像や出力先が消えないようにしました。

**動画**
- 高解像度の動画でメモリを使いすぎる問題を修正しました。
- 開始と終了の指定が正しくないとき、動画全体を処理せずエラーを表示します。
- カバー画像付きの動画を正しく読み込みます。切り出した動画の比較再生も元の位置に合うようにしました。

**AIバックエンド**
- スタートメニューに「Upscayl-Next - Set up AI backend」を追加しました（推奨インストーラー）。空白を含む場所でも動きます。
- GPU メモリが足りないとき、タイルを小さくして自動でやり直します。
- 同じ名前で拡張子の違う画像が、フォルダー処理で上書きされて消える問題と、透過 PNG の一部で透過が失われる問題を修正しました。

**その他**
- インストーラー: 画面を作り直しました。設定は1画面にまとまり、Windows のライト/ダーク設定に合わせて表示します。
- インストーラー: アプリの起動中は上書きせずに知らせます。ダウンロードが途切れたときに固まりません。
- 設定した GPU ID が再起動後に効かない問題、通知オフがすぐ反映されない問題、入力欄に貼り付けできない問題を修正しました。
- コマンドライン: PyTorch / ONNX モデルに対応し、誤った指定を無視せずエラーにします。

## English

**Auto update**
- An app installed with the recommended installer is now updated in its own folder. `Setup.exe` used to install a second copy elsewhere.
- Updates are verified with SHA-256, and a failed update restores the previous version.
- The app no longer offers an update while a job is running.

**Images**
- Dragging and dropping images and videos works again.
- Photos taken with a rotated phone are no longer saved on their side, and a selected region matches what you see.
- A stopped or failed run no longer leaves a half finished image that the next run would reuse.
- A double upscale is no longer reused as the result of a normal one (its name now contains `4x2`).
- The lens view is aligned for portrait images.
- Cancelling a file dialog keeps the current image and output folder.

**Videos**
- High-resolution videos need far less memory.
- An invalid time range is reported instead of processing the whole video.
- Videos with a cover image are read correctly, and trimmed results are compared at the right position.

**AI backend**
- The recommended installer adds "Upscayl-Next - Set up AI backend" to the Start menu. It also works in folders with spaces.
- When the GPU runs out of memory, the job is retried with smaller tiles.
- Images with the same name but different extensions no longer overwrite each other in a folder job, and palette PNGs keep their transparency.

**Other**
- Installer: a new design. All options are on one page, and it follows the Windows light or dark theme.
- Installer: it asks you to close a running app instead of mixing two versions, and an interrupted download no longer hangs.
- The GPU ID is kept after a restart, turning notifications off applies at once, and text fields accept pasted text.
- Command line: PyTorch and ONNX models are supported, and invalid options are reported.

**Updating from v2.0.2 or older:** these versions still use the old updater, so install v2.0.3 with the installer into the same folder. Later updates happen inside the app. / **v2.0.2 以前から更新する場合:** 古い更新機能が使われるため、v2.0.3 はインストーラーで同じフォルダーに入れてください。次回からはアプリ内で更新できます。

**If you use v2.0.0 or older:** its uninstaller deletes the whole installation folder. Move your own files out of it first, then install v2.0.3 into the same folder.
