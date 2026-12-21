# capslock-alt

Windows の通知領域に常駐し、CapsLock を押すと、指定時間後に <kbd>Alt</kbd> + <kbd>`</kbd> を送ります。初期値は **10 ミリ秒** です。更新前に保存した待ち時間はそのまま使えます。

## 起動

ビルド済みの `capslock-alt.exe` をダブルクリックします。常駐中は CapsLock のオン・オフが切り替わらず、長押ししてもショートカットは 1 回だけ送られます。

- **待ち時間の変更**　通知領域の上向き矢印のアイコンを右クリックし、**設定** で 0 ～ 1000 ミリ秒の整数を入力して **保存** を押します。0 は待ち時間なしです。変更は次の押下から反映されます。
- **自動起動**　同じ設定画面で **Windows へのサインイン時に自動起動する** にチェックを入れて **保存** を押します。次回のサインインから自動で常駐します。解除するにはチェックを外して保存します。
- **終了**　同じアイコンを右クリックし、**終了** を選びます。通常の CapsLock に戻ります。

自動起動は初期状態ではオフです。オンにすると、現在の実行ファイルの場所を `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run` の `capslock-alt` に登録します。ZIP は先に展開してください。実行ファイルを移動した場合は、移動先から起動して設定を保存し直してください。

設定はユーザーごとに `HKEY_CURRENT_USER\Software\capslock-alt` の `DelayMs` に保存します。キー入力の記録や外部への送信は行いません。

バッククォートには英語（米国）配列の `VK_OEM_3` を使います。キーボード配列によって対応するキーは異なります。管理者権限で動くアプリには Windows の制限で入力が届かない場合があります。

## ソースからの起動

Windows で [mise](https://mise.jdx.dev/) と Visual Studio Build Tools の「C++ によるデスクトップ開発」（Windows SDK を含む）をインストールし、このリポジトリで実行します。

```powershell
mise trust
mise install
mise run start
```

`mise run start` はリリース版をビルドしてからバックグラウンドでキーボード監視を開始します。ターミナルは閉じても構いません。再ビルドする前に、起動中のアプリは通知領域から終了してください。

- `mise run build` で `target\release\capslock-alt.exe` を生成します。
- `mise run test` で単体テストを実行します。
