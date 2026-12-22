# Upscayl-Next v2.1.0

Upscale entire folders, comics and animated GIFs, and keep the original audio in your videos. フォルダーまるごと、漫画、GIFアニメ、元の音声のままの動画に対応しました。

## 日本語

**新機能**
- **サブフォルダーごと一括処理**: 「サブフォルダーも含める」をオンにすると、中のフォルダーの画像もまとめて処理します。フォルダー構成はそのまま保たれ、前回の処理結果は自動で除外します。
- **漫画ファイル（CBZ）**: CBZを選ぶと、全ページを高画質化して新しいCBZにします。ページ名と `ComicInfo.xml` は残ります。フォルダーの中のCBZもまとめて処理できます。 スクリーントーン（網点）の多い漫画には、モデル「Remacri」（非商用）が向いています。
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
- **Subfolders**: turn on "Include subfolders" to upscale a folder and everything inside it. The folder structure is preserved, and results from earlier runs are skipped.
- **Comics (CBZ)**: upscale every page and get a new CBZ back. Page names and `ComicInfo.xml` are preserved. CBZ files inside a folder are processed too. For pages with a lot of screentone, try the Remacri model (non-commercial use only).
- **Animated GIFs**: upscale a GIF and get a GIF back, with its transparency, frame timing and loop count intact. Jagged outlines are smoothed as well.
- **Install FFmpeg from the app**: get what you need for videos with one button in the Video tab (about 115 MB). The download is verified with SHA-256, and nothing is downloaded until you click.
- **Right-click to upscale**: send images, videos, CBZ files and folders to the app from File Explorer. On Windows 11, look under "Show more options". You can turn this on or off in the settings. It is on by default in the installed version and off in the ZIP version.
- **Drop several images at once**, or a folder, to upscale them as a batch.

**Improved**
- **Audio in videos** is copied without re-encoding whenever the output format supports it. This applies to every audio track.
- **Subtitles, chapters and titles** are now preserved. Choose MKV to keep image-based subtitles such as PGS.
- **Transparent PNG and WebP**: hidden black or white no longer bleeds into the edges of cutouts.
- Opening the app while it is already running brings up the existing window.
- Command line: added `batch --recursive` and support for CBZ and GIF files.

**Updating from v2.0.2 or older:** these versions still use the old updater, so install v2.1.0 with the installer into the same folder. / **v2.0.2 以前から更新する場合:** 古い更新機能が使われるため、インストーラーで同じフォルダーに入れてください。v2.0.3 からはアプリ内で更新できます。
