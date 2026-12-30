# Upscayl-Next v3.0.0 (Orion)

A new app and a new upscaling engine. アプリと拡大エンジンを作り直しました。

> **ダウンローダーで 2.1.2 を入れた方へ:** 2.1.2 の不具合で、アプリ内の更新はできません。アプリを終了し、`Upscayl-Next-Setup-3.0.0.zip` をインストール先（通常は `%LOCALAPPDATA%\Programs\Upscayl-Next`）に上書き展開してください。または、アンインストールしてから `Upscayl-Next-Setup-3.0.0.exe` を実行してください。
>
> **If you installed 2.1.2 with the downloader:** because of a fault in 2.1.2 it cannot update from inside the app. Close the app and extract `Upscayl-Next-Setup-3.0.0.zip` over its folder (normally `%LOCALAPPDATA%\Programs\Upscayl-Next`), or uninstall it and run `Upscayl-Next-Setup-3.0.0.exe`.

> **2.1.1 以前をアンインストールする前に:** `Upscayl-Next-Setup-….exe` で入れた 2.1.1 以前の版は、アンインストールするとインストール先のフォルダーを丸ごと削除します。ほかのファイルがある場合は、先に更新するか、ファイルを移してください。
>
> **Before uninstalling v2.1.1 or older:** versions installed with `Upscayl-Next-Setup-….exe` delete their whole folder when they are uninstalled. Update first, or move your own files away.

## 日本語

### 新しいこと

- **アプリを作り直しました。** Electron をやめ、Tauri と Rust にしました。画面はこれまでと同じものを使っています。
- **自作の拡大エンジン（Vulkan）。** 同梱モデルはアプリの中で動きます。エンジンが扱えない独自モデルは、これまでどおり `upscayl-bin` で動きます。
- **動画を画像ファイルに書き出さなくなりました。** コマはメモリ上で処理します（フレーム補間を使う場合を除きます）。
- **独自の動画用 2 倍モデル「Orca SR Core」。** 動画タブの初期設定です。
- **ライブプレビュー**: 画像の見えている部分を、設定を変えながら確認できます。
- **画像の「自動」と Effort**: ファイルを見て同梱モデルを選びます。Effort（Low・Medium・High・XHigh）を上げると、複数のモデルを混ぜて元の絵に近づけます。そのぶん遅くなり、輪郭は少しやわらかくなります。名前で選んだモデルは変えません。
- **所要時間の目安**を開始前に表示します。
- **処理中は、PC が自動でスリープしません。** 画面は消えることがあります。
- **処理中に視聴**: できた部分から、元の映像と並べて再生できます。
- **差分処理**: 動画の変わらない部分の結果を再利用します。初期設定の「完全一致のみ」は、オフと同じ結果になります。

### わざと変えたこと

- バージョン 2 で中断した動画は、続きから再開できません。最初からやり直すボタンが出ます。
- 音声より遅れて始まる映像の、音ずれがなくなりました。
- 一括処理は、読めない画像があっても警告して続けます。jfif と bmp も対象になりました。
- 幅指定がオンで幅が空のとき、ファイル名に `nullpx` が付かなくなりました。
- メタデータは exiftool を使わずにコピーします。色プロファイルは常に残ります。JPEG、PNG、WebP 以外の情報は移しません。
- JPG の圧縮率の設定と、コマンドラインの `--width` が効くようになりました。
- GPU メモリが足りないとき、内蔵エンジンは表示せずに小さい単位でやり直します。
- ダウンローダーとこれまでのインストーラーをやめ、`Upscayl-Next-Setup-3.0.0.exe` にまとめました。
- Electron 版の古いファイルは、一覧にあるものだけを初回起動時に削除します。自分で置いたファイルは残ります。

### 分かっている制限

- Windows 専用です。コード署名はしていません。
- 内蔵 GPU では、画像の時間がモデルで大きく変わります。Ryzen 5 5625U で 720p の画像を 2 倍にすると、`upscayl-lite-4x` は約 3 秒、`digital-art-4x` は約 21 秒、`upscayl-standard-4x` は約 58 秒でした。30 秒の 720p 映像を Orca SR Core で 2 倍にすると、完成まで約 230 秒でした。
- 強く圧縮されたアニメ調の映像は、これまでの `realesr-animevideov3-x2` のほうがきれいなことがあります。モデルは引き続き選べます。
- 「処理中に視聴」は、H.264 の MP4 と VP9 の WebM だけです。
- 手で展開した ZIP 版は、自分では更新しません。
- Intel の GPU では試していません。

## English

### What is new

- **A new app.** Electron is gone; the app is built with Tauri and Rust. The screens are the ones you know.
- **Our own engine (Vulkan).** The bundled models run inside the app. Custom models that the engine cannot run still use `upscayl-bin`.
- **No more image files for video.** Frames are processed in memory (except with frame interpolation).
- **Our own 2x video model, Orca SR Core.** It is the default of the video tab.
- **Live preview** of the visible part of a picture while you change settings.
- **"Automatic" for pictures, with Effort**: it looks at each file and picks bundled models. A higher effort (Low, Medium, High, XHigh) mixes more models, which comes closer to the original but takes longer and gives slightly softer edges. A model you pick by name is never changed.
- **Time estimate** before a job starts.
- **The PC does not go to sleep on its own** while a job runs. The screen may still turn off.
- **Watch while processing**: play finished parts next to the source.
- **Differential processing**: unchanged parts of a video are reused. The default, "Exact changes only", gives the same result as Off.

### Changed on purpose

- Videos interrupted in version 2 cannot be resumed. The app offers to start them again.
- Video that starts later than its audio stays in sync.
- A batch warns about an unreadable image and continues. jfif and bmp are included.
- With custom width on and empty, file names no longer contain `nullpx`.
- Metadata is copied without exiftool. The colour profile is always kept; only JPEG, PNG and WebP carry other metadata.
- The JPG compression setting and the command line option `--width` now take effect.
- When GPU memory runs out, the built-in engine retries with smaller tiles without a message.
- The downloader and the old installer are replaced by `Upscayl-Next-Setup-3.0.0.exe`.
- Files of the Electron version are removed at the first start, only those on a list. Your own files stay.

### Known limits

- Windows only. The files are not code-signed.
- On an integrated GPU the time for a picture depends a lot on the model. On a Ryzen 5 5625U, a 720p picture at 2x took about 3 s with `upscayl-lite-4x`, 21 s with `digital-art-4x` and 58 s with `upscayl-standard-4x`. A 30 second 720p video at 2x with Orca SR Core took about 230 s up to the finished file.
- On strongly compressed anime the previous `realesr-animevideov3-x2` can look cleaner. It can still be chosen.
- "Watch while processing" works for H.264 MP4 and VP9 WebM.
- A ZIP unpacked by hand does not update itself.
- Intel GPUs have not been tested.
