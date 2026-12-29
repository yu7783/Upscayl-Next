# 3.0.0 リリース前の確認

2026-12-29 時点。上から順に進めます。**10の「公開」を押すと、配布済みのアプリに更新が届きます。** それより前は、利用者には何も届きません。

## 確認できていること・いないこと

確認できていること（詳しくは[V3_PARITY.md](V3_PARITY.md)。**どれもEffortを入れる前のコードでの結果**）:
- 自動テストと、ZIPを展開した版の操作（このPC、GTX 1660 SUPER、小さい素材）
- 5625Uで、720p・900コマの動画がファイル完成まで231.5秒（目標300秒以内）。画像を含む実測値は[V3_HANDOVER.md](V3_HANDOVER.md)
- コミット`cab7a5f`で、「Engine」と、Setupの試験を含む「Build for Windows」（2.1.1と2.1.2からの更新、使用中のファイルがあるときの巻き戻し、削除、新規導入）

確認できていないこと:
- [ ] Orca AutoのEffort（[V3_EFFORT.md](V3_EFFORT.md)）を入れたあとの、全部の試験（下の「Effortの確認」と手順4・5）
- [ ] 公開した版からの、実際のアプリ内更新（公開するまで試せません。2.1.2は下書きとプレリリースを見ません）
- [ ] IntelのGPU、複数GPU
- [ ] 本物のGFPGAN、Pythonモデル、FFmpegの導入、モデルのダウンロード
- [ ] 英語と日本語以外の画面

## Effortの確認

- [x] `cargo test --release --workspace`、`cargo clippy --release --all-targets -- -D warnings`、画面のテスト（`tests/*.cjs`）。GPUを使う動画の試験は分けて流す（`f677700`、このPCで合格）
- [ ] Mediumの結果、ファイル名、途中の作業の再開が、Effortの前と同じ
- [x] 画像: 写真、イラスト、文字をLow / Medium / High / XHighで1枚ずつ。フォルダー一括とプレビューも
- [x] 動画: アニメ調と実写をMedium / High / XHighで。停止と再開も
- [x] コマンドラインの`--effort`
- [ ] 画面: 日本語と英語で欄の名前が「Effort」、XHighで注意の文、動画の欄にLowがない。600（最小の窓）/ 768 / 1440の幅。日本語は確認済み。英語の画面が残り
- [ ] 5625Uで段階ごとの時間を測り、[V3_HANDOVER.md](V3_HANDOVER.md)の表を埋める。残りはイラストのHigh / XHighと、`f677700`のメモリ
- [ ] 本物の写真、イラスト、2Dアニメで、目で比べる

## 手順

1. [ ] README（日英）と[RELEASE_NOTES_v3.0.0.md](../RELEASE_NOTES_v3.0.0.md)を読む。
   ブランチ`docs/nc-models`の変更を取り込み、[V3_EFFORT.md](V3_EFFORT.md)の最後の「リリースノート用の文」を入れる。
2. [x] Electron版の削除（`electron/`、`cli/`、`installer/`、`flatpak/`、macOS用の設定、`package.json`の`build`・`main`・Electronの依存）。
   コミットの前に `cargo test --release --workspace` を実行する。2.1.2の更新テスト（`scripts/test-update.cjs`）はタグ`v2.1.2`のコードを読むので、そのまま動く。
3. [x] 版を`3.0.0`にする: `Cargo.toml`（`[workspace.package]`）、`package.json`、`package-lock.json`。
   `cargo update --workspace`で`Cargo.lock`も合わせる。`node scripts/list-licenses.cjs --check`が通ることを確認する。
4. [ ] **GitHub Supportがリポジトリをフォークのネットワークから切り離し終わるまで、push、タグ、リリースをしない。**
   終わったらpushして、ブランチ`claude/loving-newton-y1apug`で、GitHubのActionsの「Engine」と「Build for Windows」（Run workflow）が成功することを確認する。
   `cab7a5f`では成功。Effortでアプリのコードを変えたが、新しいコミットのCIはまだ実行していない。
5. [ ] 「Build for Windows」の成果物`windows-build`を自分のPCで試す。起動、画像1枚、動画1本、設定の引き継ぎ。
   2.1.2のダウンローダー版があれば、ZIPを上書き展開して起動し、設定が残ることを確認する。
6. [ ] 5625UのPCで速さを測る（900コマの動画と、720pの画像1枚）。動画は達成。画像は標準とイラスト向けが10秒に届かないが、そのまま出すと決めた。リリースノートに実測値を載せた。
   Effortを入れたあとのMedium: 動画194.0秒、写真54.0秒、文字2.6秒（`4424697`）。イラストはまだ測り直していない。
7. [ ] mainに統合する。mainのREADMEは3.0.0の名前を指すので、統合から公開までを空けない。
8. [ ] タグ`v3.0.0`をpushする。ワークフローがテストして、**下書き**のリリースを作る。
9. [ ] 下書きを確認する。
   - ファイルは4つだけ: `Upscayl-Next-Setup-3.0.0.exe`、`Upscayl-Next-Setup-3.0.0.zip`、`latest.yml`、`SHA256SUMS.txt`
   - ZIPはほかに足さない
   - 本文がリリースノートになっている
   - 「プレリリース」になっていない
10. [ ] 公開（Publish release）を押す。「Latest」になっていることを確認する。
11. [ ] 公開のあと: 2.1.2のSetup版で更新が案内され、更新できることを確認する。2.1.2のダウンローダー版では「インストールできませんでした」と出るのが想定どおりです。
12. [ ] 紹介サイトの説明とダウンロードの案内を3.0.0に直す。

## 知っておくこと

- **2.1.2のダウンローダー版は、アプリ内で更新できません。** 原因は`common/update-helpers.ts`の書き間違いで、更新の開始の目印が別の名前になり、アプリは30秒待って諦めます（タグ`v2.1.2`のコードから確認）。
  利用者はZIPの上書きかSetupで更新します。3.0では直っています。
- 2.xのダウンローダー（`Upscayl-Next-Installer-2.x.exe`）は、コードの上では3.0.0のZIPも入れられます（ファイル処理の部分はテスト済み、画面のある本体では未確認）。3.0用はないので、案内していません。
- 試しに配るなら`v3.0.0-beta.1`（プレリリース）にできます。2.1.2には案内されません。
- 公開したあとで問題が見つかったら、リリースを下書きに戻すと、新しい案内は止まります。更新済みのPCは戻りません。
