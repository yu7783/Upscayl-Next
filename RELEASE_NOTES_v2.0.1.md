# Upscayl-Next v2.0.1

A bug fix and security release. 不具合とセキュリティの修正版です。

## 日本語

**重要な修正**

- アンインストーラーは、インストール時に記録したファイルだけを削除します。以前はインストール先フォルダーを丸ごと削除していました。
- インストーラーで選んだフォルダーの中に `Upscayl-Next` フォルダーを作って入れるようになりました。
- 動画処理中に FFmpeg が終了しても、処理が止まったままにならずエラーを表示します。
- フレーム補間で数フレームずつ欠けて音声がずれる問題を修正しました。
- RIFE 補間を「再開可能」オフまたは5秒プレビューで使うと、2倍・4倍速になる問題を修正しました。
- 「停止」が他の処理やキューに影響したり、止めた処理が再び動き出したりする問題を修正しました。
- キューに追加した1枚の画像が必ず失敗する問題を修正しました。

**その他の修正**

- キュー: 実行中のジョブを中止するボタンを追加。フォルダーの2回処理と「上書きしない」設定も反映します。
- アップスケーラーが異常終了したとき、「成功」ではなくエラーを表示します。
- フォルダー処理: 形式を変えてもメタデータをコピーし、顔補正は新しく作った画像だけに適用します。
- 抽出中に停止した動画の一時ファイルが残らないようにしました。
- モデルカタログ: 入手できなくなった3モデルを差し替え、ダウンロードを SHA-256 で検証します。
- CLI: `--overwrite`、`--double`、`--face-restore` が正しく働きます。既にあるファイルは `--overwrite` を付けない限り処理しません。
- HAT/DAT/SUPIR の出力に出ていた1ピクセルの黒い縁と、日本語パスでの顔補正の失敗を修正しました。

**セキュリティ**

- Electron を 33 から 44 へ、その他の依存パッケージも更新しました。
- 画面側の権限を絞り、外部で開くリンクを Web とメールだけに制限しました。
- チェックサムのないリリースはインストールしません。

**v2.0.0 以前を使っている方へ:** 旧版のアンインストーラーはフォルダーを丸ごと削除します。インストール先に自分のファイルがある場合は、先に移してください。同じフォルダーへ v2.0.1 を上書きインストールすると、新しいアンインストーラーに置き換わります。

また、v2.0.0 のアプリ内更新は、署名のないこの更新を受け付けない可能性が高いため、`Upscayl-Next-Installer-2.0.1.exe` をダウンロードして更新してください。

## English

**Important fixes**

- The uninstaller removes only the files recorded during installation. It used to delete the whole installation folder.
- The installer creates an `Upscayl-Next` subfolder in the folder you choose.
- Video jobs report an error instead of hanging when FFmpeg exits early.
- Frame interpolation no longer drops frames, which made the audio drift.
- RIFE no longer produces 2x/4x speed videos for non-resumable jobs and the 5 second preview.
- Stop affects only the job it belongs to, and stopped jobs stay stopped.
- Adding a single image to the queue no longer always fails.

**Other fixes**

- Queue: running jobs can be cancelled; folder jobs honour double upscale, and "don't overwrite" is respected.
- A crash of the upscaler is reported as an error instead of a success.
- Folders: metadata is copied when the format changes, and faces are restored only in new results.
- Stopping during frame extraction leaves no temporary files behind.
- Model catalog: three models that were no longer available were replaced, and downloads are verified with SHA-256.
- CLI: `--overwrite`, `--double` and `--face-restore` work as documented. Existing files are skipped unless `--overwrite` is given.
- Fixed a black 1 px border in HAT/DAT/SUPIR results and face restoration with non-ASCII paths.

**Security**

- Updated Electron from 33 to 44, and the other dependencies.
- Reduced the privileges of the user interface; only web and mail links open externally.
- Releases without checksums are not installed.

**If you use v2.0.0 or older:** its uninstaller deletes the whole installation folder. Move your own files out of it first. Installing v2.0.1 into the same folder replaces the old uninstaller.

The in-app updater of v2.0.0 will most likely reject this unsigned update, so please update with `Upscayl-Next-Installer-2.0.1.exe`.
