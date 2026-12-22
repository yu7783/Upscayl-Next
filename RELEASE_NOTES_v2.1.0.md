# Upscayl-Next v2.1.0

Whole folder trees, comics, animated GIFs and videos with their original sound. フォルダーまるごと、漫画、GIFアニメ、元の音声のままの動画に対応しました。

## 日本語

**新機能**
- **サブフォルダーごと一括処理**: 「サブフォルダーも含める」をオンにすると、中のフォルダーの画像もまとめて処理します。フォルダー構成はそのまま保たれ、前回の処理結果は自動で除外します。
- **漫画ファイル（CBZ）**: CBZを選ぶと、全ページを高画質化して新しいCBZにします。ページ名と `ComicInfo.xml` は残ります。フォルダーの中のCBZもまとめて処理できます。
- **GIFアニメ**: GIFのまま高画質化できます。ふちも滑らかになります。透明部分、1コマごとの表示時間、ループ回数を保ちます。
- **FFmpegをアプリ内で導入**: 動画に必要なFFmpegを、動画タブのボタンから入れられます（約115 MB）。SHA-256で検証してから使い、ボタンを押すまで何もダウンロードしません。
- **右クリックから高画質化**: エクスプローラーで画像・動画・CBZ・フォルダーを右クリックして開けます。Windows 11では「その他のオプションを確認」の中にあります。設定の「右クリックメニュー」でオン・オフできます（インストーラー版は最初からオン、ZIP版はオフ）。
- **複数の画像をまとめてドロップ**: 複数の画像やフォルダーを、画面にドロップするだけで一括処理できます。

**改善**
- **動画の音声**: 出力形式が対応していれば、再圧縮せず元の音声をそのまま入れます。すべての音声トラックが対象です。
- **字幕・チャプター**: これまで消えていた字幕、チャプター、タイトルを残します。画像形式の字幕（PGSなど）を残すにはMKVを選んでください。
- **透過PNG・WebP**: 切り抜き画像のふちに、見えない黒や白がにじむ問題を修正しました。
- 起動中にもう一度開くと、2つ目の画面を出さずに今の画面を使います。
- コマンドライン: `batch --recursive`、CBZ、GIFに対応しました。

## English

**New**
- **Subfolders**: turn on "Include subfolders" to upscale a whole folder tree. The structure is kept, and earlier results are skipped.
- **Comics (CBZ)**: every page is upscaled into a new CBZ. Page names and `ComicInfo.xml` are kept. CBZ files inside a folder are processed too.
- **Animated GIFs** stay GIFs, with their transparency, the timing of every frame and the number of loops.
- **Install FFmpeg from the app**: one button in the Video tab (about 115 MB). It is verified with SHA-256, and nothing is downloaded before you press it.
- **Right-click to upscale**: open images, videos, CBZ files and folders from Explorer. On Windows 11 the entry is under "Show more options". You can turn it on or off in the settings (on when installed, off in the ZIP version).
- **Drop several images** or a folder into the window to upscale them as a batch.

**Improved**
- **Sound in videos** is copied without re-encoding when the output format supports it, for every audio track.
- **Subtitles, chapters and titles** are kept. They used to be lost. Choose MKV to keep picture-based subtitles such as PGS.
- **Transparent PNG and WebP**: hidden black or white no longer bleeds into the edges of cut-out pictures.
- Opening the app again uses the existing window.
- Command line: `batch --recursive`, CBZ and GIF support.
