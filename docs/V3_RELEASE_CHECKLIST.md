# 3.0.0 リリース前の確認

2026-12-29 時点。上から順に進めます。**10の「公開」を押すと、配布済みのアプリに更新が届きます。** それより前は、利用者には何も届きません。

## 確認できていること・いないこと

確認できていること（詳しくは[V3_PARITY.md](V3_PARITY.md)）:
- 自動テストと、ZIPを展開した版の操作（このPC、GTX 1660 SUPER、小さい素材）
- 5625Uで、拡大処理だけの速さ（720pの1コマ約0.2秒）

確認できていないこと:
- [ ] 本物のSetup: ワークフロー「Build for Windows」がテストします。最終のコミットで成功するまで未確認
- [ ] 5625Uで、720p・900コマの動画がファイル完成まで300秒以内か
- [ ] 公開した版からの、実際のアプリ内更新（公開するまで試せません。2.1.2は下書きとプレリリースを見ません）
- [ ] IntelのGPU、複数GPU
- [ ] 本物のGFPGAN、Pythonモデル、FFmpegの導入、モデルのダウンロード
- [ ] 英語と日本語以外の画面

## 手順

1. [ ] README（日英）と[RELEASE_NOTES_v3.0.0.md](../RELEASE_NOTES_v3.0.0.md)を読む。
2. [ ] `electron/`、`cli/`、`installer/`と、それ用の設定（`package.json`の`main`、`scripts`、`build`、Electronの依存）を削除する。
   `common/types/types.d.ts`が`electron/types`を読み込んでいるので、先に移す。削除のあと `npm test`、`npm run build`、`cargo test --release --workspace`、
   `node scripts/list-licenses.cjs` を実行する。
3. [ ] 版を`3.0.0`にする: `Cargo.toml`（`[workspace.package]`）、`package.json`、`package-lock.json`。
   `cargo update --workspace`で`Cargo.lock`も合わせる。`node scripts/list-licenses.cjs --check`が通ることを確認する。
4. [ ] ブランチ`claude/loving-newton-y1apug`で、GitHubのActionsの「Engine」と「Build for Windows」（Run workflow）が成功することを確認する。
5. [ ] 「Build for Windows」の成果物`windows-build`を自分のPCで試す。起動、画像1枚、動画1本、設定の引き継ぎ。
   2.1.2のダウンローダー版があれば、ZIPを上書き展開して起動し、設定が残ることを確認する。
6. [ ] 5625UのPCで速さを測る（900コマの動画と、720pの画像1枚）。届かなければ、リリースノートの「分かっている制限」を実測値に直すか、公開を止める。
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
