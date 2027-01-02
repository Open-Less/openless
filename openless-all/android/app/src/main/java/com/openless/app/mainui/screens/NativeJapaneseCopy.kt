package com.openless.app.mainui.screens

/** Japanese native UI catalog. Keys are the canonical English copy, shared across screens. */
internal object NativeJapaneseCopy {
    private val messages = listOf("""
Allow cursor context|カーソル周辺の文脈の読み取りを許可
When cursor context is off, text before and after the editor cursor is not read or sent. Debug recordings contain your voice; retain them only for troubleshooting.|カーソルの文脈をオフにすると、カーソル前後の文章は読み取られず送信されません。デバッグ録音には音声が含まれるため、問題の調査時だけ保存してください。
The active channel is not ready. Check its configuration or select another channel.|選択中のチャネルは準備ができていません。設定を確認するか別のチャネルを選択してください。
Disable channel (keep configuration)|チャネルを無効にする（設定を保持）
Enable channel|チャネルを有効にする
Advanced text processing|テキスト処理の詳細設定
Skip polish threshold (characters; 0 disables)|文章調整をスキップする文字数（0 で無効）
Polish context window (minutes; 0 disables)|文章調整の文脈保持時間（分、0 で無効）
Enable polish strategy|文章調整の戦略を有効にする
Advanced controls apply to the next request; polish strategy uses the saved strategy script.|詳細設定は次回の処理から反映されます。文章調整の戦略には保存済みのスクリプトを使用します。
Bottom offset|下端の余白
History is retained by entry count; debug audio is cleaned up by age. Lower limits prune older data on subsequent writes. Retain audio only for troubleshooting.|履歴は件数、デバッグ録音は日数で保存します。上限を減らすと次回の書き込み時に古いデータが削除されます。録音は問題の調査時だけ保存してください。
The snapshot contains fields this device cannot restore losslessly. Restore did not complete. Keep your data and provide OpenLessSyncRestore logs.|この端末で情報を失わずに復元できない項目が含まれています。復元は完了していません。データを保持し、OpenLessSyncRestore のログを提供してください。
Merge verification failed; local changes were rolled back. Preview again before retrying; nothing was replayed automatically.|マージの検証に失敗し、端末の変更を元に戻しました。再試行前に再プレビューしてください。自動再送はしません。
Merge needs safe recovery; writes are paused. Keep local data and refresh status.|安全な復旧が必要なため書き込みを停止しました。端末データを保持し、状態を更新してください。
The merge preview expired or this device is busy. Reopen the preview and review choices before merging.|プレビューが期限切れか端末が使用中です。再度開き、選択を確認してからマージしてください。
Choose a version for every conflict before merging.|すべての競合で残すバージョンを選択してください。
Merge did not complete. Refresh status and preview again; it will not be resubmitted automatically.|マージは完了していません。状態を更新して再プレビューしてください。自動再送はしません。
Continue enabling automatic sync|自動同期の有効化を続ける
Check system permissions|システム権限を確認
Retained entries (5–200)|保存件数（5～200 件）
History entry limit|履歴の保存件数
Debug audio retention duration|デバッグ録音の保存期間
Enter 0–365 days|0～365 日で入力してください
Enter 5–200 entries|5～200 件で入力してください
Remember sync key on this device (background sync after restart)|この端末に同期鍵を保存（再起動後もバックグラウンド同期）
When off, automatic sync lasts only for this process; unlock again after restart. Android Keystore protects the key, not your password.|オフの場合、自動同期は現在のプロセス内のみです。再起動後は再度解除してください。パスワードではなく同期鍵を Android Keystore で保護します。
Based on actual Android runtime dependencies. Tap a project for its offline license, source and notices; original license texts are unchanged.|Android の実際の実行時依存関係に基づく一覧です。項目をタップすると、ライセンス・出典・告知をオフラインで確認できます。ライセンス原文は変更していません。
Application license|アプリのライセンス
Android open-source dependencies|Android のオープンソース依存関係
Native engines and dictionaries|ネイティブエンジンと辞書
Rust core and JNI dependencies|Rust コアと JNI の依存関係
Proprietary SDK terms|非オープンソース SDK の利用規約
Google Play services and ML Kit are not open-source projects; Google terms apply.|Google Play services と ML Kit はオープンソースではなく、Google の利用規約が適用されます。
This SDK is not licensed as open source. Refer to the Google terms above.|この SDK はオープンソースとして提供されていません。上記の Google 利用規約をご確認ください。
Unavailable; reopen this page to retry|読み取れません。このページを開き直してください。
Traditional: transcribe speech, then process text. Multimodal: send audio directly to an audio model. Translation can still use the text model.|従来モードは音声認識の後にテキストを処理します。マルチモーダルモードは音声を直接モデルに送ります。翻訳では引き続きテキストモデルを利用できます。
Enabled channels are used in order; the check marks the preferred channel. LM Studio connects to a language model server on a computer, not an offline speech model on this phone.|有効な接続先を順に使用し、チェックは優先接続先を示します。LM Studio はパソコン上の言語モデルサーバーに接続します。スマートフォン内のオフライン音声モデルではありません。
Download and select on-device speech recognition models|端末内の音声認識モデルをダウンロード・選択
Connect to LM Studio on your computer; this does not run a language model on the phone. Use a LAN address reachable from the phone (e.g. http://192.168.1.10:1234/v1) and the loaded model ID. localhost means this phone. API Key is optional.|パソコン上の LM Studio に接続します。スマートフォン内で言語モデルを実行する機能ではありません。端末から接続できる LAN アドレス（例：http://192.168.1.10:1234/v1）と読み込み済みのモデル ID を入力してください。localhost はこの端末を指します。API キーは任意です。
Configuration is encrypted on this device. Leave a saved key blank to keep it. Saving does not test the network.|設定はこの端末内で暗号化して保存されます。保存済みキーは空欄で保持されます。保存時にネットワーク接続テストは行いません。
Optional for custom endpoints; leave blank to keep a saved key|カスタム接続先では任意。空欄で保存済みキーを保持
Microphone allowed. Tap Start recording again.|マイクの使用が許可されました。もう一度「録音開始」をタップしてください。
Microphone was not allowed. Enable it in Android app settings, then return and start manually.|マイクの使用が許可されていません。Android のアプリ設定で許可し、戻って手動で録音を開始してください。
Home|ホーム
History|履歴
Words|単語
Settings|設定
Style|スタイル
My styles|マイスタイル
Market|マーケット
Translate|翻訳
Connecting native data service…|データサービスに接続中…
Native data service is not ready. Recording and overlay have not been enabled.|データサービスの準備ができていません。録音とフローティング表示は有効になっていません。
Retry connection|接続を再試行
Could not open file picker|ファイル選択を開けませんでした
Voice edit is being migrated|音声編集は移行中です
The native editor port is not connected. No external text will be read, replaced or inserted.|エディターが接続されていません。他のアプリのテキストの読み取り・置換・挿入は行いません。
OK|OK
Delete this history entry and its recordings?|この履歴と録音を削除しますか？
Cancel|キャンセル
Delete|削除
Entry deleted, but some audio files could not be removed.|履歴は削除されましたが、一部の音声ファイルを削除できませんでした。
Close and check|閉じて確認
Deletion was not confirmed; it will not be retried automatically.|削除を確認できませんでした。自動的には再試行しません。
Microphone permission|マイクの権限
Audio is captured only when you start recording. Allowing permission does not automatically start capture; tap Start again.|録音を開始したときだけ音声を収集します。権限の許可だけでは録音は始まりません。もう一度開始をタップしてください。
Not now|後で
Continue|続ける
Could not open permission request. Check microphone permission in Android app settings.|権限のリクエストを開けませんでした。Android のアプリ設定でマイクの権限を確認してください。
Back to parent|前の画面に戻る
Dictionary backup and advanced maintenance|辞書のバックアップと高度な管理
Search styles|スタイルを検索
Clear search|検索をクリア
Close search|検索を閉じる
Voice input|音声入力
Cancel recording|録音をキャンセル
Original|原文
Result|結果
Share result|結果を共有
Share via…|共有先…
Share did not complete. Please retry.|共有が完了しませんでした。再試行してください。
Copy result|結果をコピー
Copied to clipboard; no external editor was modified.|クリップボードにコピーしました。他のアプリの入力欄は変更していません。
Copy did not complete. Please retry.|コピーが完了しませんでした。再試行してください。
Could not start. Check permission and recording service.|開始できませんでした。権限と録音サービスを確認してください。
Action did not complete. Check recording state.|操作が完了しませんでした。録音状態を確認してください。
Recording port migration is in progress; recording is not ready.|録音機能は移行中のため、まだ利用できません。
The recording controller is not connected.|録音コントローラーが接続されていません。
Recording service is not ready.|録音サービスの準備ができていません。
Tap to start recording|タップして録音を開始
Preparing recording…|録音を準備中…
Starting microphone…|マイクを起動中…
Recording|録音中
Recognizing and processing…|認識・処理中…
Completed. Results have not been inserted into an external editor.|完了しました。他のアプリの入力欄には挿入していません。
Recording did not complete. You can start again.|録音が完了しませんでした。もう一度開始できます。
Waiting for microphone permission. Tap Start again after allowing it.|マイクの許可を待っています。許可後にもう一度開始をタップしてください。
The first tap only requests microphone permission; recording will not start automatically.|最初のタップではマイクの権限だけをリクエストします。録音は自動的に始まりません。
Stop recording|録音を停止
Working…|処理中…
Enable microphone|マイクを有効にする
Start recording|録音開始
Refreshing…|更新中…
Release to refresh|離して更新
Pull to refresh|引っ張って更新
Could not load market|マーケットを読み込めませんでした
Refresh failed; showing previous results|更新に失敗したため、前の結果を表示しています
Retry when connected. Installed styles remain available.|接続後に再試行してください。インストール済みのスタイルは引き続き利用できます。
Retry|再試行
No matching styles|一致するスタイルがありません
Try another keyword, or clear the search to browse all styles|別のキーワードを試すか、検索をクリアしてすべてのスタイルを表示してください
Reload installation status|インストール状態を再読み込み
Showing the first 200 items. Narrow the search to find more.|先頭の200件を表示しています。検索条件を絞り込んでください。
Previous query results remain below|前の検索結果を下に表示しています
Loading…|読み込み中…
All styles loaded|すべてのスタイルを読み込みました
Style selected|スタイルを選択しました
Installed|インストール済み
Operation not confirmed. Checking installation; no automatic retry.|操作を確認できませんでした。インストール状態を確認しています。自動再試行はしません。
Unavailable; refresh to retry|利用できません。更新して再試行してください
Not available in this version|このバージョンでは利用できません
Speech configuration|音声の構成
Processing mode|処理モード
Choose transcription or an audio model and manage providers.|文字起こしまたは音声モデルを選び、プロバイダーを管理します。
Speech recognition|音声認識
Text processing|テキスト処理
Audio model|音声モデル
Configured|設定済み
Not configured|未設定
Local speech models|ローカル音声モデル
Manage models|モデルを管理
View model catalog|モデル一覧を表示
These checks do not send audio or test the network. Test connections in the provider editor. Unused processing modes do not need configuration.|この確認では音声の送信や接続テストは行いません。接続テストはプロバイダーの編集画面で行ってください。使用しない処理モードの設定は不要です。
Recording and input|録音と入力
Could not open app settings|アプリ設定を開けませんでした
Floating overlay|フローティング表示
Keyboard and system permissions|キーボードとシステム権限
Review settings|設定を確認
Manage the keyboard, accessibility and background permissions.|キーボード、ユーザー補助、バックグラウンドの権限を管理します。
Checks never start recording or grant permissions. Review and confirm permissions in system settings.|状態の確認だけで録音を開始したり権限を付与したりすることはありません。システム設定で確認してください。
Data and privacy|データとプライバシー
History retention|履歴の保存件数
Debug recordings|デバッグ用録音
Retaining audio|音声を保存する
Not retaining audio|音声を保存しない
Debug recordings contain your voice; retain them only for troubleshooting. Review old records before changing retention.|デバッグ用録音にはあなたの音声が含まれます。問題の調査時だけ保存してください。保存期間の変更前に古い履歴を確認してください。
About the app|アプリについて
App version|アプリのバージョン
Data service|データサービス
Connected|接続済み
Connection unavailable|接続できません
A data service connection is not a model connection test. Keys, internal IDs and diagnostic logs are not displayed here.|データサービスへの接続はモデルの接続テストではありません。ここにキー、内部ID、診断ログは表示しません。
Status checks|状態の確認
Refresh checks|状態を更新
Reload configuration and permissions without changing settings.|設定を変更せず、構成と権限を再読み込みします。
Allowed|許可済み
Not allowed|未許可
System permission required|システム権限が必要です
Visible|表示中
Hidden|非表示
Speak naturally, write easily|自然に話して、手軽に書く
A style for every occasion|場面に合ったスタイルを
Your words, recognized better|あなたの言葉を、より正確に
Use the OpenLess keyboard and floating overlay in other apps|他のアプリで OpenLess キーボードとフローティング表示を使えます
Concise speech, formal letters and technical writing|簡潔な文章、丁寧な手紙、技術文書に
Add names and terminology that matter to you|よく使う名前や専門用語を追加しましょう
Total characters|合計文字数
Total sessions|合計回数
Time saved|節約した時間
chars|文字
sessions|回
min · estimate|分・推定
Speech settings|音声設定
Keyboard settings|キーボード設定
Floating overlay & permissions|フローティング表示と権限
In-app recording|アプリ内録音
Time unknown|時刻不明
Today|今日
Yesterday|昨日
Recording incomplete|録音未完了
Cancelled|キャンセル済み
Transcription incomplete|文字起こし未完了
No text recognized|テキストを認識できませんでした
Polishing incomplete; original retained|文章調整は未完了です。原文を保持しました
Text retained; insertion incomplete|テキストは保持しています。挿入は未完了です
Incomplete|未完了
No text|テキストなし
Audio retained|音声保存済み
No matching settings|一致する設定がありません
Account|アカウント
常用输入与语音|よく使う入力と音声
GitHub sign-in and encrypted sync status|GitHub ログインと暗号化同期の状態
Input and speech|入力と音声
Keyboard, speech and polishing|キーボード、音声と文章調整
System and appearance|システムと外観
Input schemes, dictionaries and key feedback|入力方式、辞書、キーの反応
Diagnostics and advanced|診断と詳細設定
Speech, polishing and translation|音声、文章調整と翻訳
Recognition engine, models and microphone access; polishing and translation share a text model|認識エンジン、モデル、マイクの権限。文章調整と翻訳はテキストモデルを共用します
Recognition engine, models and microphone access|認識エンジン、モデル、マイクの権限
General|一般
Light, dark or follow system|ライト、ダーク、またはシステムに合わせる
Help and about|ヘルプとアプリ情報
Status unavailable|状態を取得できません
Signed in|ログイン済み
Signed out|未ログイン
Sync ready|同期の準備完了
Syncing|同期中
Sync locked|同期ロック中
Sync needs attention|同期の確認が必要です
Sync off|同期オフ
Load more|さらに読み込む
Your words, all in one place|あなたの言葉を、ひとつの場所に
Search transcripts|文字起こしを検索
All|すべて
Audio|音声
Could not load. Loaded records are retained; please retry.|読み込めませんでした。読み込み済みの履歴は保持しています。再試行してください。
Loading records…|履歴を読み込み中…
No matching records|一致する履歴がありません
No history yet|履歴はまだありません
Try another keyword or change the filter.|別のキーワードを試すか、フィルターを変更してください。
Your completed dictations will appear here.|完了した音声入力がここに表示されます。
Disabled|無効
Learned|学習済み
Manual|手動
Unknown source|不明なソース
Selected|選択済み
Not selected|未選択
Service status|サービスの状態
Checking…|確認中…
Could not read Shizuku status; retry|Shizuku の状態を取得できませんでした。再試行してください
Service and permission|サービスと権限
Check status|状態を確認
Request Shizuku permission|Shizuku の権限をリクエスト
Confirm permission in Shizuku|Shizuku で権限を確認してください
Request not accepted. Check the manager and service.|リクエストが受け付けられませんでした。管理アプリとサービスを確認してください。
Open Shizuku manager|Shizuku 管理アプリを開く
Could not open Shizuku manager|Shizuku 管理アプリを開けませんでした
Shizuku is optional. Status checks never request permission or modify accessibility services.|Shizuku の利用は任意です。状態の確認で権限を要求したりユーザー補助サービスを変更したりすることはありません。
Accessibility recovery|ユーザー補助の復旧
Recover accessibility service|ユーザー補助サービスを復旧
Recovery runs only after confirmation. If it fails, review accessibility in Android settings.|確認後にのみ復旧を実行します。失敗した場合は Android のユーザー補助設定を確認してください。
Recover accessibility service?|ユーザー補助サービスを復旧しますか？
Use existing Shizuku authorization to check and recover the service. No permission is granted automatically.|既存の Shizuku 権限でサービスを確認・復旧します。権限が自動的に付与されることはありません。
Recover|復旧
Checking and recovering…|確認・復旧中…
Close|閉じる
Recovery completed. Check the connection state.|復旧が完了しました。接続状態を確認してください。
Recovery not confirmed. Check the service in Android settings.|復旧を確認できませんでした。Android の設定でサービスを確認してください。
Copy content|内容をコピー
Retry details|詳細を再読み込み
Reload content|内容を再読み込み
Prompt|プロンプト
Examples|使用例
Back|戻る
Could not confirm installation status. Reload to check.|インストール状態を確認できませんでした。再読み込みしてください。
Market details|マーケットの詳細
Loading details…|詳細を読み込み中…
Could not load market details|マーケットの詳細を読み込めませんでした
Input|入力
Output|出力
No preview content available|プレビュー内容がありません
This style provides no examples|このスタイルには使用例がありません
Local examples unavailable; reload content|ローカルの使用例を取得できません。内容を再読み込みしてください
The market preview provides no examples. Install to inspect actual examples in the style pack|マーケットのプレビューには使用例がありません。インストールするとスタイルパック内の使用例を確認できます
Content empty or too large; not copied|内容が空か大きすぎるため、コピーしませんでした
Content copied|内容をコピーしました
Copy failed|コピーに失敗しました
Current style|現在のスタイル
Use this style|このスタイルを使う
Download and install|ダウンロードしてインストール
Operation not confirmed. Checking installation status.|操作を確認できませんでした。インストール状態を確認中です。
Remove this style|このスタイルを削除
In use|使用中
Use|使用する
Built-in|内蔵
Protected|保護済み
System|システムに合わせる
Light|ライト
Dark|ダーク
Save not confirmed. Reopen to check; no automatic retry.|保存を確認できませんでした。画面を開き直して確認してください。自動再試行はしません。
Appearance mode|表示モード
Could not read appearance settings|外観設定を読み込めませんでした
Theme colors|テーマカラー
Accent color|アクセントカラー
Light canvas|ライトモードの背景
Sky gradient|空のグラデーション
Plain gray|シンプルなグレー
Language|言語
Interface language|表示言語
Processing pipeline|処理パイプライン
Speech recognition providers|音声認識プロバイダー
Multimodal audio models|マルチモーダル音声モデル
Traditional|従来方式
Multimodal model|マルチモーダルモデル
Automatic polishing|自動文章調整
Automatic polishing: configuration unavailable|自動文章調整：設定を取得できません
Switching pipelines does not delete the other mode's providers or keys.|パイプラインを切り替えても、他のモードのプロバイダーやキーは削除されません。
The preferred enabled channel is used first. Manage local Sherpa recognition on the models page.|有効な優先チャンネルを最初に使用します。ローカルの Sherpa 認識はモデル画面で管理してください。
Used for polishing and translation. Recognition without a text model remains available.|文章調整と翻訳に使用します。テキストモデルを使わない音声認識は引き続き利用できます。
Provider selected|プロバイダーを選択しました
Selection not confirmed; reopen to check|選択を確認できませんでした。開き直して確認してください
Microphone access is required for transcription|文字起こしにはマイクの権限が必要です
Grant access|アクセスを許可
Speech recognition engine|音声認識エンジン
On-device speech|端末内音声認識
On-device recognition · Available offline|端末内で認識・オフライン対応
Custom speech API|カスタム音声 API
Use a configured speech recognition provider|設定済みの音声認識プロバイダーを使用
Models and resources|モデルとリソース
Capture and permissions|録音と権限
Audio processing|音声処理
Voice enhancement|音声強化
Noise reduction · AGC · Dereverb · Equalizer|ノイズ除去・AGC・残響軽減・イコライザー
Enhancement settings apply to the next recording.|音声強化の設定は次の録音から適用されます。
Could not open system settings|システム設定を開けませんでした
Model status updated|モデルの状態を更新しました
Local recognition model|ローカル認識モデル
Checking model status…|モデルの状態を確認中…
Could not read model status; retry|モデルの状態を取得できませんでした。再試行してください
This version only supports a read-only model catalog|このバージョンではモデル一覧の閲覧のみ可能です
Local model preparation failed; retry the download|ローカルモデルの準備に失敗しました。ダウンロードを再試行してください
Model download in progress; view progress in model management|モデルをダウンロード中です。モデル管理で進捗を確認できます
Selected model files are missing; download again|選択したモデルのファイルがありません。再ダウンロードしてください
Local model ready|ローカルモデルの準備完了
Local models available; not selected|ローカルモデルがありますが、未選択です
Local model download required|ローカルモデルのダウンロードが必要です
Check model|モデルを確認
Manage Sherpa models|Sherpa モデルを管理
Downloads, checks, selection and cleanup|ダウンロード、確認、選択、削除
Pipeline status is unconfirmed. Reopen this page.|パイプラインの状態を確認できません。画面を開き直してください。
Switch the pipeline to Transcribe + polish first|先にパイプラインを「文字起こし＋文章調整」に切り替えてください
Choose local recognition model|ローカル認識モデルを選択
No downloaded models. Download one first.|ダウンロード済みのモデルがありません。先にダウンロードしてください。
Selection is saved automatically; other models are kept.|選択は自動保存されます。他のモデルは保持されます。
Model selection is not supported in this version|このバージョンではモデルを選択できません
Model selected; checking status|モデルを選択しました。状態を確認中です
Selection not confirmed; checking status|選択を確認できませんでした。状態を確認中です
Providers not loaded; try again shortly|プロバイダーが未読み込みです。しばらくして再試行してください
Choose speech recognition provider|音声認識プロバイダーを選択
Select an enabled provider as preferred. Enable disabled providers in their configuration first.|有効なプロバイダーを優先に設定できます。無効なプロバイダーは先に設定画面で有効にしてください。
 · Disabled|・無効
Add provider|プロバイダーを追加
Enable and prefer this provider in its configuration|設定画面で有効にして優先に設定
Preferred provider saved; checking status|優先プロバイダーを保存しました。状態を確認中です
Save not confirmed; checking status|保存を確認できませんでした。状態を確認中です
Could not load; retry|読み込めませんでした。再試行してください
Showing the first 100 channels.|先頭の100チャンネルを表示しています。
+ Add provider|＋ プロバイダーを追加
Configure provider|プロバイダーを設定
Add speech recognition provider|音声認識プロバイダーを追加
Add text processing provider|テキスト処理プロバイダーを追加
Done|完了
This login-bound channel is read-only in the native UI|このログイン連携チャンネルは表示のみ可能です
Save not confirmed; check status|保存を確認できませんでした。状態を確認してください
Deletion not confirmed; checking|削除を確認できませんでした。確認中です
The current processing mode cannot be changed here|現在の処理モードはここでは変更できません
Processing mode unavailable|処理モードを取得できません
Could not read processing mode. Reopen this page.|処理モードを読み込めませんでした。画面を開き直してください。
Saving…|保存中…
Saved automatically|自動保存しました
Save not confirmed. Checking status.|保存を確認できませんでした。状態を確認中です。
Could not open system settings. Check them manually.|システム設定を開けませんでした。手動で確認してください。
Keyboard and typing|キーボードと入力
Keyboard layout and feedback|キーボードの配列とフィードバック
Height, haptics, Pinyin and learned dictionaries|高さ、振動、ピンイン、学習辞書
IME status|入力方法の状態
Enabled|有効
Not enabled|未有効
Default|既定
Not default|既定ではありません
Switch to OpenLess keyboard|OpenLess キーボードに切り替え
Could not open keyboard picker|キーボード選択を開けませんでした
Enable OpenLess in system settings, then select it with the system picker. Keyboard preferences take effect in the dedicated settings page.|システム設定で OpenLess を有効にし、入力方法の選択画面で選んでください。キーボードの詳細は専用の設定画面で変更できます。
System permissions and background|システム権限とバックグラウンド
Overlay permission|他のアプリの上に表示する権限
Accessibility service|ユーザー補助サービス
Used to enter speech results in other apps|音声認識の結果を他のアプリに入力するために使用します
Background battery restriction|バックグラウンドの電池制限
Exempt|制限なし
Restricted|制限あり
Notification permission|通知の権限
Confirm permissions in Android settings. Status refreshes on return; this page never starts recording or grants permission automatically.|Android の設定で権限を確認してください。戻ると状態を更新します。この画面が自動で録音を開始したり権限を付与したりすることはありません。
Shizuku|Shizuku
Shizuku status and recovery|Shizuku の状態と復旧
Service checks, permission and accessibility recovery|サービス確認、権限、ユーザー補助の復旧
Unavailable|利用不可
Applies to the next recording. Uses RNNoise, AGC and lightweight comb-filter dereverb, not acoustic echo cancellation requiring a speaker reference.|次の録音から適用されます。RNNoise、AGC、軽量なコムフィルターによる残響軽減を使用します。スピーカーの参照信号が必要な音響エコーキャンセルではありません。
Could not read enhancement settings. Reopen to retry.|音声強化の設定を読み込めませんでした。開き直して再試行してください。
Background noise reduction|背景ノイズ除去
Volume leveling|音量の均一化
Dereverberation|残響除去
Restore defaults|初期設定に戻す
Search target languages…|翻訳先の言語を検索…
Could not load; tap to retry|読み込めませんでした。タップして再試行
Default output language|既定の出力言語
Output language default translation|出力言語の既定の翻訳
Output language|出力言語
Add a target language first|先に翻訳先の言語を追加してください
Target languages|翻訳先の言語
No target languages yet|翻訳先の言語はまだありません
No matching languages|一致する言語がありません
+ Add language|＋ 言語を追加
This version provides read-only target language settings.|このバージョンでは翻訳先言語の閲覧のみ可能です。
Translation model|翻訳モデル
Model|モデル
Keep at least one target language|翻訳先の言語を1つ以上残してください
Save not confirmed. Reloaded; check before retrying|保存を確認できませんでした。再読み込みしました。再試行前に確認してください
Current|現在
Get|取得
Play recording|録音を再生
Recording position|再生位置
Recording file unavailable. It may have expired.|録音ファイルを利用できません。保存期間が過ぎた可能性があります。
This record has no recording.|この履歴に録音はありません。
Recording availability is unknown for this record.|この履歴の録音の有無を確認できません。
Tap play to listen|再生をタップして聴く
Audio is busy. Try again shortly.|音声が使用中です。しばらくして再試行してください。
Pause|一時停止
Could not play this recording. Your text is still available.|録音を再生できませんでした。テキストは引き続き利用できます。
Local speech model management is not available in this version.|このバージョンではローカル音声モデルの管理は利用できません。
Could not read model status. Refresh to retry.|モデルの状態を取得できませんでした。更新して再試行してください。
Refresh status|状態を更新
Loading model catalog…|モデル一覧を読み込み中…
Local model catalog|ローカルモデル一覧
No model catalog entries|モデル一覧に項目がありません
Partial download|一部ダウンロード済み
Not installed|未インストール
This version provides a read-only catalog; downloading, deleting and switching models are unavailable.|このバージョンでは一覧の閲覧のみ可能です。モデルのダウンロード、削除、切り替えは利用できません。
Could not read model catalog; refresh to retry.|モデル一覧を読み込めませんでした。更新して再試行してください。
""", """
Download and recognition preferences|ダウンロードと認識の設定
Use local model if cloud ASR fails|クラウド音声認識の失敗時にローカルモデルを使用
No available model selected|利用可能なモデルが選択されていません
Download the fallback model first. Disable an active or reserved fallback model before deleting it.|先に代替モデルをダウンロードしてください。使用中または予約済みの代替モデルを削除する前に無効にしてください。
Current model|現在のモデル
Selected; model files missing|選択済みですが、モデルファイルがありません
Download failed; retry available|ダウンロードに失敗しました。再試行できます
Download cancelled|ダウンロードをキャンセルしました
Partially downloaded|一部ダウンロード済み
Cancel download|ダウンロードをキャンセル
Download source|ダウンロード元
Recommended source|推奨のダウンロード元
Disable local model|ローカルモデルを無効にする
Resume download|ダウンロードを再開
Download|ダウンロード
Clear partial download|ダウンロード途中のファイルを削除
Clear downloaded partial files?|ダウンロード途中のファイルを削除しますか？
Use this model|このモデルを使う
Delete model|モデルを削除
Delete the installed model?|インストール済みのモデルを削除しますか？
Cancelling…|キャンセル中…
Preparing download…|ダウンロードを準備中…
Confirm|確認
Operation not confirmed. Check the status before retrying.|操作を確認できませんでした。再試行前に状態を確認してください。
This Android host does not support this operation. Settings unchanged.|この Android ホストはこの操作に対応していません。設定は変更されていません。
Configuration restore in progress; retry shortly|設定を復元中です。しばらくして再試行してください
Manage personal dictionary|個人辞書を管理
Capture only when recording is started|録音開始時のみ音声を収集
No unsolicited clipboard reads|クリップボードを勝手に読み取りません
Daily typing is not uploaded|普段の入力内容はアップロードしません
Enable keyboard|キーボードを有効にする
Enable OpenLess and select it in Android keyboard settings.|Android のキーボード設定で OpenLess を有効にして選択してください。
Styles and translation|スタイルと翻訳
Change polishing styles or target languages on the Styles page.|スタイル画面で文章調整のスタイルや翻訳先言語を変更できます。
History and dictionary|履歴と辞書
Keep transcription records and frequently used terms.|文字起こしの履歴とよく使う単語を保存します。
Offline speech and Pinyin keyboard|オフライン音声認識とピンインキーボード
Style polishing and live translation|スタイルに合わせた文章調整とリアルタイム翻訳
Personal dictionary and encrypted sync|個人辞書と暗号化同期
Acknowledgements|謝辞
Third-party components|サードパーティー製コンポーネント
The app is AGPL-3.0-only. Component licenses ship with resources; prototype component rows have no click handler.|このアプリのライセンスは AGPL-3.0-only です。各コンポーネントのライセンスはアプリに同梱されています。コンポーネント行にタップ操作はありません。
Keyboard preview|キーボードのプレビュー
en|en
Layout and size|配列とサイズ
Reset|リセット
Keyboard height|キーボードの高さ
Enable OpenLess keyboard|OpenLess キーボードを有効にする
1. Add keyboard|1. キーボードを追加
Added|追加済み
Not added|未追加
2. Switch to OpenLess|2. OpenLess に切り替え
Open system settings|システム設定を開く
Android system and permissions|Android システムと権限
Keyboard and floating overlay|キーボードとフローティング表示
Select phrases|単語を選択
Refresh account status|アカウント状態を更新
Deselect all|すべて選択解除
Select all|すべて選択
Exit selection|選択を終了
Add phrase|単語を追加
More vocabulary actions|その他の辞書操作
Finish editing styles|スタイルの編集を終了
Edit styles|スタイルを編集
Import style pack|スタイルパックをインポート
Finish editing languages|言語の編集を終了
Edit target languages|翻訳先の言語を編集
Search settings…|設定を検索…
Search settings|設定を検索
This feature is still being ported; no operation was performed.|この機能は移植中です。操作は実行していません。
Could not load. Please retry.|読み込めませんでした。再試行してください。
A save from the previous screen may already have completed. Data has been reloaded; check before acting. It will not be retried automatically.|前の画面での保存が完了している可能性があります。データを再読み込みしました。操作前に確認してください。自動再試行はしません。
Vocabulary|辞書
Styles|スタイル
Marketplace|マーケット
Translation|翻訳
Could not open keyboard settings|キーボード設定を開けませんでした
This data preview shows the first 100 items; further paging is not yet connected.|このプレビューでは先頭の100件を表示します。追加ページの読み込みは未対応です。
Phrase (up to 20 characters)|単語（20文字以内）
Edit phrase|単語を編集
Save|保存
Disable phrase|単語を無効にする
Enable phrase|単語を有効にする
Change phrase status?|単語の状態を変更しますか？
Delete phrase|単語を削除
Delete this phrase?|この単語を削除しますか？
Phrase already exists|この単語はすでに登録されています
Use at most 20 characters|20文字以内で入力してください
Could not check existing phrases. Close and retry.|既存の単語を確認できませんでした。閉じて再試行してください。
Enter a phrase|単語を入力してください
Phrase cannot contain newlines or exceed 512 bytes|単語に改行を含めたり512バイトを超えたりすることはできません
This operation is not ported; nothing was saved.|この操作は移植されていません。保存はしていません。
Close and refresh|閉じて更新
Save could not be confirmed. Close and refresh to check; this dialog will not resend the operation.|保存を確認できませんでした。閉じて更新し、確認してください。このダイアログから操作を再送することはありません。
Appearance theme|外観テーマ
Save not confirmed. Close to check; it will not be retried automatically.|保存を確認できませんでした。閉じて確認してください。自動再試行はしません。
Shortening retention may remove older records. Debug recordings contain your voice; enable only for troubleshooting.|保存期間を短くすると古い履歴が削除されることがあります。デバッグ録音にはあなたの音声が含まれます。問題の調査時だけ有効にしてください。
Retention days (0 for no time limit)|保存日数（0で無期限）
Retain debug audio|デバッグ用音声を保存
History and audio retention|履歴と音声の保存
Confirm save|保存を確認
Enter a non-negative integer|0以上の整数を入力してください
Allow display over other apps in system settings|システム設定で他のアプリの上への表示を許可してください
Overlay is not enabled by this build or host|このビルドまたはホストではフローティング表示が有効になっていません
Overlay visible|フローティング表示中
Overlay hidden|フローティング非表示
Always|常に表示
Off|オフ
Background only|バックグラウンド時のみ
Overlay display mode|フローティング表示モード
Recording gesture|録音の操作
Tap|タップ
Long press|長押し
Overlay size|フローティング表示のサイズ
Language and appearance|言語と外観
Privacy|プライバシー
Typing settings|入力設定
Input schemes and dictionaries|入力方式と辞書
Appearance and layout|外観と配列
Key feedback and gestures|キーの反応とジェスチャー
Smart assistance and shortcuts|入力支援とショートカット
Cross-device and experiments|端末間連携と実験機能
Fuzzy Pinyin|あいまいピンイン
Add keyboard|キーボードを追加
Developer mode|開発者モード
Help|ヘルプ
Release notes|リリースノート
Open-source licenses|オープンソースライセンス
Account and cloud sync|アカウントとクラウド同期
Advanced settings|詳細設定
Speech provider configuration|音声プロバイダーの設定
Language model configuration|言語モデルの設定
Multimodal audio model|マルチモーダル音声モデル
About OpenLess|OpenLess について
Read-only in this version|このバージョンでは閲覧のみ
Android platform extensions|Android プラットフォーム拡張
Display status|表示状態
Enable floating overlay|フローティング表示を有効にする
Save was not confirmed. Reloading status.|保存を確認できませんでした。状態を再読み込みしています。
Display mode|表示モード
Display preferences do not grant overlay permission. Enable it separately in Android settings.|表示設定だけでは権限は付与されません。Android の設定で別途許可してください。
Back to history|履歴に戻る
Share text|テキストを共有
Record details|履歴の詳細
Loading record…|履歴を読み込み中…
Your full transcript will appear shortly.|まもなく文字起こしの全文が表示されます。
Record unavailable|履歴を利用できません
This record is no longer available. It may have been deleted or removed by retention.|この履歴は利用できなくなりました。削除されたか、保存期間が過ぎた可能性があります。
Could not load record|履歴を読み込めませんでした
Could not load this record. Please retry.|この履歴を読み込めませんでした。再試行してください。
Copied|コピーしました
Voice entry|音声入力
Final text|最終テキスト
Original transcript|元の文字起こし
Copy original|原文をコピー
After vocabulary correction|辞書による補正後
Copy corrected text|補正後のテキストをコピー
Entry actions|履歴の操作
Could not open sharing|共有を開けませんでした
Re-transcription of saved recordings is not available in this version.|このバージョンでは保存済み録音の再文字起こしは利用できません。
Delete history entry|履歴を削除
Deleting also removes this entry’s saved recording.|削除すると、この履歴の録音も削除されます。
Add target languages|翻訳先の言語を追加
Account sync is not provided by this host.|このホストはアカウント同期に対応していません。
Could not complete. Check network, password and sync status before retrying.|完了できませんでした。再試行前にネットワーク、パスワード、同期状態を確認してください。
Could not read the returned status.|返された状態を読み取れませんでした。
Cloud backup status|クラウドバックアップの状態
Sync connection|同期接続
Signed in to GitHub|GitHub にログイン済み
Signed out of GitHub|GitHub からログアウト済み
Loading account|アカウントを読み込み中
GitHub account status unavailable; refresh to retry|GitHub アカウントの状態を取得できません。更新して再試行してください
Welcome to OpenLess|OpenLess へようこそ
GitHub verified · Sign-in retained|GitHub 認証済み・ログインを保持
Sign in with GitHub for cross-device sync|GitHub にログインして端末間で同期
Connected to custom sync server|カスタム同期サーバーに接続済み
Custom sync server disconnected|カスタム同期サーバーは未接続
Verified|認証済み
Copy authorization code|認証コードをコピー
Reopen browser|ブラウザーを開き直す
Cancel sign-in|ログインをキャンセル
Sign in with GitHub|GitHub でログイン
Sign out|ログアウト
Sign out of GitHub?|GitHub からログアウトしますか？
Signing out stops cross-device sync. You can sign in again anytime.|ログアウトすると端末間同期が停止します。いつでも再ログインできます。
Disconnect sync|同期を切断
Disconnect sync?|同期を切断しますか？
Connect to custom server|カスタムサーバーに接続
Sync server|同期サーバー
Creating a secure GitHub authorization session…|安全な GitHub 認証セッションを作成中…
Restoring pending sign-in…|保留中のログインを復元中…
Your code is ready. Authorize in the browser, then return to sign in automatically.|コードを発行しました。ブラウザーで認証して戻ると、自動でログインします。
Checking GitHub authorization…|GitHub の認証を確認中…
Cancelling and clearing sign-in…|ログインをキャンセルして消去中…
Authorization expired. Start sign-in again.|認証の有効期限が切れました。ログインをやり直してください。
GitHub authorization was denied or cancelled. Start again.|GitHub の認証が拒否またはキャンセルされました。やり直してください。
Sign-in cancelled; pending session cleared.|ログインをキャンセルし、保留中のセッションを消去しました。
Could not open a browser. Visit github.com/login/device manually and enter the code above.|ブラウザーを開けませんでした。github.com/login/device を開き、上のコードを入力してください。
Could not copy the code. Enter the code above manually.|コードをコピーできませんでした。上のコードを手動で入力してください。
GitHub timed out. Check your network and retry; your session is retained.|GitHub への接続がタイムアウトしました。ネットワークを確認して再試行してください。セッションは保持しています。
Could not establish a secure GitHub connection. Check network, proxy and device time. TLS verification stays enabled.|GitHub への安全な接続を確立できませんでした。ネットワーク、プロキシ、端末の時刻を確認してください。TLS 検証は有効のままです。
GitHub sign-in could not complete. A pending session will retry automatically. Tap Refresh, or cancel and start again.|GitHub ログインを完了できませんでした。保留中のセッションは自動再試行されます。更新するか、キャンセルしてやり直してください。
GitHub rejected the device-login configuration. Please report this; repeated attempts will not fix it.|GitHub が端末ログインの設定を拒否しました。再試行では解決しないため、この問題をご報告ください。
Could not confirm session cleanup. Automatic polling stopped; tap Cancel sign-in again.|セッションの消去を確認できませんでした。自動確認を停止しました。もう一度ログインのキャンセルをタップしてください。
Could not securely save the session. Browser not opened; check device secure storage.|セッションを安全に保存できませんでした。ブラウザーは開いていません。端末の安全なストレージを確認してください。
Invalid authorization session. Start sign-in again.|認証セッションが無効です。ログインをやり直してください。
End-to-end encrypted cloud sync (E2EE)|エンドツーエンド暗号化クラウド同期（E2EE）
Review conflicts|競合を確認
Recovery required|復旧が必要です
Sync failed; refresh before retrying|同期に失敗しました。再試行前に更新してください
Pending sync|同期待ち
Unlocked · Automatic sync|ロック解除済み・自動同期
Locked (password required)|ロック中（パスワードが必要）
Encrypted cloud sync|暗号化クラウド同期
Automatic encrypted sync|自動暗号化同期
Sync now|今すぐ同期
Delete encrypted cloud backup|暗号化クラウドバックアップを削除
Delete encrypted cloud backup?|暗号化クラウドバックアップを削除しますか？
Removes server backups but keeps local data. This cannot be undone.|サーバーのバックアップを削除し、ローカルデータは保持します。この操作は取り消せません。
Delete cloud backup|クラウドバックアップを削除
Enter sync password|同期パスワードを入力
Your password protects end-to-end encryption and cannot be recovered. It is not stored on this device.|パスワードはエンドツーエンド暗号化を保護し、復元できません。この端末には保存しません。
Change sync password|同期パスワードを変更
Unlock end-to-end encrypted sync|エンドツーエンド暗号化同期のロックを解除
Set sync password|同期パスワードを設定
Use at least 6 characters|6文字以上で入力してください
Passwords do not match|パスワードが一致しません
Enable end-to-end encrypted sync|エンドツーエンド暗号化同期を有効にする
Encrypt and sync settings, dictionary, styles, history and provider credentials to this server. Your password cannot be recovered. Review again after changing server or account.|設定、辞書、スタイル、履歴、プロバイダーの認証情報を暗号化してこのサーバーに同期します。パスワードは復元できません。サーバーやアカウントの変更後は再度確認してください。
Agree and continue|同意して続ける
App settings|アプリ設定
Appearance settings|外観設定
Provider channels|プロバイダーチャンネル
Provider credentials|プロバイダーの認証情報
Cloud dictionary entries|クラウド辞書の項目
Vocabulary presets|辞書のプリセット
Correction rules|補正ルール
Cloud style settings|クラウドスタイル設定
Activity|アクティビティ
Device settings|端末設定
Merge applies these choices; Core merges non-conflicting data. Review device-specific settings.|統合時にこの選択を適用し、競合しないデータは Core が統合します。端末固有の設定を確認してください。
Review local audio, model paths and device-specific settings|ローカル音声、モデルのパス、端末固有の設定を確認
Merge cloud and local data|クラウドとローカルのデータを統合
Restore and merge conflicts|復元と競合の統合
Custom HTTPS URL (blank for official)|カスタム HTTPS URL（空欄で公式）
Access token (enter again to reconfigure)|アクセストークン（再設定時は再入力）
Server address|サーバーアドレス
Sync server URL|同期サーバー URL
Custom-server access token (required by Android host)|カスタムサーバーのアクセストークン（Android ホストで必須）
Enter an HTTPS URL|HTTPS URL を入力してください
Enter an access token|アクセストークンを入力してください
No phrases yet|単語はまだありません
Add names and terms you want recognized.|認識させたい名前や用語を追加してください。
Load more phrases|単語をさらに読み込む
Copy selected|選択項目をコピー
Delete selected|選択項目を削除
Search phrases|単語を検索
Vocabulary is already empty|辞書はすでに空です
Deleting; please wait…|削除中です。お待ちください…
No matching phrases|一致する単語がありません
Clear the search or switch source to see other phrases|検索をクリアするか、ソースを切り替えて他の単語を表示してください
Clear vocabulary|辞書を空にする
Selection is too large; select fewer phrases|選択数が多すぎます。単語の数を減らしてください
Selected phrases copied|選択した単語をコピーしました
Could not copy; retry|コピーできませんでした。再試行してください
Clearing vocabulary is unavailable in this version|このバージョンでは辞書の一括削除は利用できません
This deletes the whole vocabulary, not just filtered results. This cannot be undone.|絞り込み結果だけでなく、辞書全体を削除します。この操作は取り消せません。
This cannot be undone.|この操作は取り消せません。
Clear|クリア
Deletion not confirmed; stopped. Close to reload and check. Nothing will be retried automatically.|削除を確認できなかったため停止しました。閉じて再読み込みし、確認してください。自動再試行はしません。
No custom styles yet|カスタムスタイルはまだありません
Browse the marketplace or import a local ZIP style pack|マーケットを見るか、ローカルの ZIP スタイルパックをインポートしてください
Browse marketplace|マーケットを見る
Import style|スタイルをインポート
Style content|スタイルの内容
Style details|スタイルの詳細
Remove this style?|このスタイルを削除しますか？
Styles are unavailable in this version|このバージョンではスタイルを利用できません
Could not confirm styles. Reload to check.|スタイルを確認できませんでした。再読み込みしてください。
Import is unavailable in this version|このバージョンではインポートを利用できません
Style updated|スタイルを更新しました
Operation not confirmed. Checking state; no automatic retry.|操作を確認できませんでした。状態を確認中です。自動再試行はしません。
Disable this style|このスタイルを無効にする
Enable this style|このスタイルを有効にする
View details|詳細を表示
Copy prompt|プロンプトをコピー
Content|内容
Style information|スタイル情報
Version|バージョン
Base mode|基本モード
Author|作者
Details unavailable; retry|詳細を取得できません。再試行してください
Style actions|スタイルの操作
Restore default|初期設定に戻す
Could not read prompt|プロンプトを読み込めませんでした
Content is empty or too large to copy|内容が空か、大きすぎるためコピーできません
Reading style archive…|スタイルのアーカイブを読み込み中…
Could not read archive. It must be nonempty and at most 4 MiB.|アーカイブを読み込めませんでした。空ではなく、4 MiB 以下のファイルが必要です。
Style imported|スタイルをインポートしました
Import not confirmed. Check the style list.|インポートを確認できませんでした。スタイル一覧を確認してください。
Volcano Ark|Volcano Ark
Volcengine|Volcengine
SiliconFlow|SiliconFlow
Alibaba Cloud|Alibaba Cloud
iFlytek|iFlytek
Tencent Cloud|Tencent Cloud
StepFun|StepFun
Zhipu|Zhipu
Custom compatible API|カスタム互換 API
Anthropic-compatible API|Anthropic 互換 API
Xiaomi MiMo|Xiaomi MiMo
Alibaba Coding|Alibaba Coding
Local speech model|ローカル音声モデル
Local Whisper|ローカル Whisper
System speech recognition|システム音声認識
Local Qwen speech|ローカル Qwen 音声認識
Other provider|その他のプロバイダー
Foundry local model|Foundry ローカルモデル
Local model|ローカルモデル
Model type not confirmed|モデルの種類を確認できません
No time limit|無期限
Transcription and text processing|文字起こしとテキスト処理
DeepSeek mode|DeepSeek モード
Another saved mode|他の保存済みモード
Shizuku is not installed|Shizuku がインストールされていません
Shizuku is not running|Shizuku が起動していません
Shizuku authorization required|Shizuku の認証が必要です
Shizuku authorized; input connection ready|Shizuku 認証済み・入力接続の準備完了
Shizuku authorized; accessibility connection not ready|Shizuku 認証済み・ユーザー補助接続は未準備
Shizuku status is unavailable; check again|Shizuku の状態を取得できません。もう一度確認してください
Base URL|ベース URL
API Key|API キー
App Key|アプリキー
Access Key|アクセスキー
App ID|アプリ ID
Secret ID|シークレット ID
Secret Key|シークレットキー
Server address not confirmed|サーバーアドレスを確認できません
Official sync service|公式同期サービス
Custom sync service|カスタム同期サービス
Restore in progress; settings unchanged|復元中です。設定は変更されていません
Unknown; choose a value|不明です。値を選択してください
Phrases · Clipboard · AI|定型文・クリップボード・AI
LAN microphone|LAN マイク
Display and typography|表示と文字
Small|小
Medium|中
Large|大
Keyboard form and font|キーボードの形とフォント
Key feedback|キーのフィードバック
Strong|強
Maximum|最大
Vibration duration (ms)|振動の長さ（ミリ秒）
Gestures and triggers|ジェスチャーと起動操作
Primary letter gesture (exclusive)|文字キーの主ジェスチャー（排他）
Glide|スライド入力
Overlay handwriting|重ね書き手書き
Swipe cursor|スワイプでカーソル移動
Swipe-up requires both distance and minimum delay; no added wait by default. Glide, ink and cursor modes require transactional IME; space-cursor and delete gestures are independent.|上スワイプには距離と最小時間の両方が必要です。既定では追加の待ち時間はありません。スライド・手書き・カーソルモードには実験版 IME が必要です。スペースキーのカーソル操作と削除ジェスチャーは独立しています。
Keyboard form|キーボードの形
Normal|通常
Left-handed|左手用
Right-handed|右手用
Floating|フローティング
Split|分割
Local font|ローカルフォント
Sans|ゴシック体
Serif|明朝体
Mono|等幅
Form and font apply when refocusing the transactional keyboard; private or unverifiable editors retain the safe normal keyboard.|形とフォントは実験版キーボードに再フォーカスすると適用されます。プライベート欄や確認できない入力欄では安全な通常キーボードを使用します。
Customize toolbar|ツールバーをカスタマイズ
Visibility and order|表示と並び順
Handwriting ink|手書きのインク
Blue|青
Black|黒
Red|赤
Transactional IME experiments|トランザクション型 IME の実験機能
Professional schemes and smart gestures require the master switch and refocusing a normal short text field. Disabled in private/password fields; unverifiable editors retain the legacy path. Space/candidate/Enter confirms; AI results never insert automatically.|高度な入力方式とジェスチャーを使うには総合スイッチを有効にし、通常の短文入力欄に再フォーカスしてください。プライベート・パスワード欄では無効です。確認できない入力欄では従来方式を使います。スペース・候補・Enter で確定します。AI の結果が自動挿入されることはありません。
Cross-device connection|端末間接続
Pair LAN remote microphone|LAN リモートマイクをペアリング
Scan computer pairing code; confirm before capture|PC のペアリングコードを読み取り、録音前に確認します
Default input|既定の入力
Default typing layout|既定の入力配列
Chinese scheme|中国語入力方式
English|英語
Fuzzy Pinyin · 10 groups|あいまいピンイン・10グループ
Local contact dictionary|ローカル連絡先辞書
Explicit import · local only|明示的なインポート・ローカルのみ
Input schemes and dictionary assets|入力方式と辞書データ
Full Pinyin|フルピンイン
Flypy|小鶴ダブルピンイン
Natural|自然碼
Microsoft|Microsoft
Sogou|Sogou
ABC|ABC
Pinyin Jiajia|ピンイン加加
Ziguang|紫光
Wubi 86|五筆86
Wubi 98|五筆98
Bundled in APK|APK に同梱
Not packaged|未同梱
Wubi 86 dictionary|五筆86辞書
Wubi 98 dictionary|五筆98辞書
Optional Wanxiang LTS · ~382 MB|任意の万象 LTS・約382 MB
Asset presence is not deployment readiness. Missing Wanxiang falls back to base dictionaries. No unverified downloads: rebuild with --wanxiang for the verified model. Wubi requires explicit selection after four codes.|データの存在は利用準備の完了を意味しません。万象がない場合は基本辞書を使います。未検証のダウンロードは行いません。検証済みモデルは --wanxiang で再ビルドしてください。五筆は4コード入力後に明示的な候補選択が必要です。
Base Pinyin dictionaries|基本ピンイン辞書
Cloud candidates default off and are disabled in private/password fields; learned terms are not uploaded. Experimental professional schemes are independent of base Rime settings.|クラウド候補は既定でオフで、プライベート・パスワード欄では無効です。学習語はアップロードしません。実験的な高度入力方式は基本 Rime 設定とは独立しています。
Fuzzy penalty (higher is conservative)|あいまい一致のペナルティ（高いほど慎重）
Candidates and typing|候補と入力
Formula calculator|数式計算
Built into transactional mode: 12*(3+4)=; tap result to confirm|実験版モード内蔵：12*(3+4)= の結果をタップして確定
Unified clipboard suggestions|統合クリップボード候補
Both switches are required. No automatic system clipboard reads; up to 20 entries, unpinned entries expire after 1 hour. No private-field suggestions.|両方のスイッチが必要です。システムのクリップボードは自動読み取りしません。最大20件で、固定していない項目は1時間後に期限切れになります。プライベート欄では候補を表示しません。
Local phrases and contacts|ローカル定型文と連絡先
Manage phrases|定型文を管理
Categories, search, pinning, date/time templates|分類、検索、固定、日時テンプレート
AI and translation|AI と翻訳
AI/cloud translation sends confirmed selection or draft, not the full field. Results are previews requiring explicit insertion/replacement. Remote capture is managed by its pairing page.|AI・クラウド翻訳には確認済みの選択範囲または下書きのみを送信し、入力欄全体は送信しません。結果はプレビューで、挿入・置換には明示的な操作が必要です。リモート録音はペアリング画面で管理します。
Experimental data|実験機能のデータ
Clear learning, rejection, calibration and symbol frequency|学習、却下、補正、記号頻度を消去
Clear experimental data?|実験機能のデータを消去しますか？
Clears on return to keyboard; legacy and personal dictionaries stay intact.|キーボードに戻ると消去します。従来の辞書と個人辞書は保持します。
Requested; clears on return to keyboard|受け付けました。キーボードに戻ると消去します
System keyboard|システムキーボード
Kaomoji|顔文字
Voice keyboard|音声キーボード
Numbers|数字
Chinese / English|中国語 / 英語
 move up|を上に移動
 move down|を下に移動
Applies on return to keyboard.|キーボードに戻ると適用されます。
Applies immediately; remove a tool before adding at the limit.|すぐに適用されます。上限に達したら、追加する前にツールを削除してください。
Delete channel?|チャンネルを削除しますか？
Configuration and credentials will be removed. This cannot be undone.|設定と認証情報を削除します。この操作は取り消せません。
Last test succeeded|前回のテストは成功しました
Last test failed; test again|前回のテストは失敗しました。再テストしてください
Could not open page|画面を開けませんでした
Loading providers…|プロバイダーを読み込み中…
Could not read configuration. Nothing changed. Close and retry.|設定を読み込めませんでした。変更はしていません。閉じて再試行してください。
Choose provider|プロバイダーを選択
Provider|プロバイダー
Choose ⌄|選択 ⌄
Model name|モデル名
Stored in local keystore|ローカルのキーストアに保存
Leave blank to keep saved key|保存済みのキーを使う場合は空欄
Show|表示
Hide|非表示
Streaming output|ストリーミング出力
Streaming output: configuration unavailable on this host|ストリーミング出力：このホストでは設定できません
Lower first-token latency · Streaming configuration unavailable on this host|最初の応答を高速化・このホストではストリーミング設定は利用できません
Provider type cannot be changed|プロバイダーの種類は変更できません
Saving is not supported; configuration unchanged|保存に対応していません。設定は変更されていません
Save not fully confirmed; some fields may have been written. Close and check. No automatic retry.|保存を完全には確認できませんでした。一部の項目は保存された可能性があります。閉じて確認してください。自動再試行はしません。
This section is still being migrated on this host. Existing data is not cleared.|この機能は移行中です。既存のデータは削除されません。
Lock sync key|同期キーをロック
Current sync password|現在の同期パスワード
Confirm sync password|同期パスワードの確認
Secondary key labels|キーの補助文字を表示
Dedicated number row|独立した数字行
Candidate size|候補の文字サイズ
Pinyin in candidate bar (off: preedit row)|候補欄にピンインを表示（オフ：独立した入力欄）
Key popups|キーポップアップ
Key sounds (respects system sound)|キー操作音（システムの音設定に従う）
Key vibration|キーの振動
Vibration intensity|振動の強さ
Swipe up for symbols in tap mode|タップモードで上にスワイプして記号入力
Long-press delay (ms)|長押しの待ち時間（ミリ秒）
Minimum swipe-up delay (ms)|上スワイプの最小時間（ミリ秒）
Swipe-up distance (dp)|上スワイプの距離（dp）
Lightweight handwriting (transactional)|軽量手書き認識（実験版モード）
Dynamic ink (pressure / speed)|動的な筆跡（筆圧・速度）
Stroke width (dp)|筆跡の太さ（dp）
Stroke color|筆跡の色
Fade ink (retain recognition strokes)|筆跡を薄くする（認識用の筆跡は保持）
Experimental rollout master switch (off by default)|実験機能の総合スイッチ（既定でオフ）
Streaming speech draft (one final polish)|リアルタイム音声下書き（最後に1回文章調整）
Session personalization (normal fields only)|セッションの個人化（通常の入力欄のみ）
Rank32 reranking (refocus to apply)|Rank32 の候補並べ替え（再フォーカス時に適用）
To keep your full Pinyin choices after restart, turn on the experimental master switch, Session personalization and Rank32 reranking separately, then refocus a normal text field.|全拼（フルピンイン）で選んだ候補を再起動後も記憶するには、実験機能の総合スイッチ、セッションの個人化、Rank32 の候補並べ替えをそれぞれオンにし、通常の入力欄に再度フォーカスしてください。
Calibrate touch on raw confirmation|原文確定時にタッチ位置を補正
Traditional output (off: simplified)|繁体字出力（オフ：簡体字）
T9|T9 配列
No model channels configured. Tap Add provider below to get started.|モデルのチャンネルは未設定です。下の「プロバイダーを追加」から設定してください。
Test channel|チャンネルをテスト
Testing channel…|チャンネルをテスト中…
Test succeeded: channel is reachable|テスト成功：チャンネルに接続できました
Test failed: check credentials, model, endpoint and network, then retry|テスト失敗：認証情報、モデル、接続先、ネットワークを確認して再試行してください
Weekly public dictionary updates (learning stays local)|公開辞書の週次更新（学習データは端末内のみ）
Google cloud candidates (sends current Pinyin)|Google クラウド候補（現在のピンインを送信）
Double-space period|スペース2回で句点を入力
Single-tap Shift locks capitals|Shift を1回タップして大文字を固定
Chinese/English auto-spacing|中国語と英語の間に自動でスペース
Chinese/digit auto-spacing|中国語と数字の間に自動でスペース
Emoji suggestions (not first)|絵文字の候補（先頭には表示しない）
rq date / sj time templates|rq で日付・sj で時刻テンプレート
Local session clipboard history|端末内のセッションクリップボード履歴
Suggest explicitly imported history|明示的に取り込んだ履歴を候補に表示
Recall phrases by body prefix|本文の先頭から定型文を検索
Unified AI panel (confirm each send)|統合 AI パネル（送信ごとに確認）
Translation input (offline phrases by default)|翻訳入力（既定ではオフライン定型文）
Translate via configured LLM (sends source)|設定済み LLM で翻訳（原文を送信）
Haptics on|振動オン
Haptics off|振動オフ
Experiments on|実験機能オン
Experiments off|実験機能オフ
NormalTap|通常のタップ
OverlayHandwriting|重ね書き手書き
SwipeCursor|スワイプでカーソル移動
LeftHanded|左手用
RightHanded|右手用
full|フルピンイン
flypy|小鶴ダブルピンイン
natural|自然碼
microsoft|Microsoft
sogou|Sogou
abc|ABC
pyjj|ピンイン加加
ziguang|紫光
wubi86|五筆86
wubi98|五筆98
 · Traditional|・繁体字
 · Simplified|・簡体字
More actions|その他の操作
Close menu|メニューを閉じる
Add word|単語を追加
Help center|ヘルプセンター
Privacy and data|プライバシーとデータ
OpenLess blue|OpenLess ブルー
Sky blue|スカイブルー
Cyan|シアン
Indigo|インディゴ
Emerald|エメラルド
Asset presence is not deployment readiness. Wubi requires explicit selection after four codes.|データの存在は利用準備の完了を意味しません。五筆は4コード入力後に明示的な候補選択が必要です。
Delete and free space|削除して空き容量を増やす
Wanxiang sentence model|万象文言語モデル
Optional offline sentence language model. Basic offline input works without downloading it. ~384 MB; verified and Rime redeployed automatically.|任意のオフライン文言語モデルです。ダウンロードしなくても基本のオフライン入力は使えます。約384 MB。検証後にRimeを自動で再配置します。
Model license and notices|モデルのライセンスと注意事項
Stored locally only; cancelled/failed downloads never install partial files. Sentence scoring is used by transactional Pinyin; basic input does not require it.|端末内にのみ保存します。中断・失敗したダウンロードの不完全なファイルはインストールしません。文スコアリングはトランザクション型拼音で使われ、基本入力には不要です。
Checking model…|モデルを確認中…
Not downloaded · basic offline input available|未ダウンロード · 基本のオフライン入力は利用可能
Downloading|ダウンロード中
Verifying, installing and redeploying…|検証・インストール・再配置中…
Installed · 384 MB|インストール済み · 384 MB
Deleting and restoring base decoding…|削除して基本デコードを復元中…
Cancelled · basic offline input available|キャンセル済み · 基本のオフライン入力は利用可能
Operation failed; retry available. Basic offline input is unaffected|操作に失敗しました。再試行できます。基本のオフライン入力には影響しません
Retry download|ダウンロードを再試行
    """).asSequence().flatMap { it.trimIndent().lineSequence() }.filter { '|' in it }.associate {
        it.substringBefore('|') to it.substringAfter('|')
    }
    private val patterns = listOf(
        Regex("(\\d+) days") to { m: MatchResult -> "${m.groupValues[1]}日" },
        Regex("(\\d+) downloads") to { m: MatchResult -> "ダウンロード ${m.groupValues[1]}回" },
        Regex("(\\d+) likes") to { m: MatchResult -> "いいね ${m.groupValues[1]}件" },
        Regex("(\\d+) matches · searching remaining records…") to { m: MatchResult -> "${m.groupValues[1]}件一致・残りの履歴を検索中…" },
        Regex("(\\d+) matching records") to { m: MatchResult -> "${m.groupValues[1]}件の履歴が一致" },
        Regex("Showing (\\d+) of (\\d+) items") to { m: MatchResult -> "${m.groupValues[2]}件中${m.groupValues[1]}件を表示" },
        Regex("(\\d+) s") to { m: MatchResult -> "${m.groupValues[1]}秒" },
        Regex("(\\d+) min (\\d+) s") to { m: MatchResult -> "${m.groupValues[1]}分${m.groupValues[2]}秒" },
        Regex("(\\d+) characters") to { m: MatchResult -> "${m.groupValues[1]}文字" },
        Regex("(\\d+) phrases") to { m: MatchResult -> "${m.groupValues[1]}件の単語" },
        Regex("(\\d+) selected") to { m: MatchResult -> "${m.groupValues[1]}件を選択" },
        Regex("Clear all (\\d+) phrases\\?") to { m: MatchResult -> "全${m.groupValues[1]}件の単語を削除しますか？" },
        Regex("Delete (\\d+) selected phrases\\?") to { m: MatchResult -> "選択した${m.groupValues[1]}件の単語を削除しますか？" },
        Regex("Deleted (\\d+) phrases") to { m: MatchResult -> "${m.groupValues[1]}件の単語を削除しました" },
        Regex("Deleting (\\d+) / (\\d+)") to { m: MatchResult -> "削除中 ${m.groupValues[1]} / ${m.groupValues[2]}" },
        Regex("Estimated (\\d+) minutes saved versus typing 40 characters per minute") to { m: MatchResult -> "毎分40文字の入力と比べ、約${m.groupValues[1]}分を節約" },
        Regex("Enter this code on GitHub · Expires in (\\d+)s") to { m: MatchResult -> "GitHub でこのコードを入力・${m.groupValues[1]}秒後に期限切れ" },
        Regex("Conflicts: (\\d+)") to { m: MatchResult -> "競合：${m.groupValues[1]}件" },
        Regex("(.+): use cloud version \\(off keeps local\\)") to { m: MatchResult -> "${m.groupValues[1]}：クラウド版を使用（オフでローカル版を保持）" },
        Regex("Signed in · (.+)") to { m: MatchResult -> "ログイン済み・${m.groupValues[1]}" },
        Regex("Version: (.+)") to { m: MatchResult -> "バージョン：${m.groupValues[1]}" },
        Regex("Base mode: (.+)") to { m: MatchResult -> "基本モード：${m.groupValues[1]}" },
        Regex("Fallback model: (.+)") to { m: MatchResult -> "代替モデル：${m.groupValues[1]}" },
        Regex("Remove (.+)") to { m: MatchResult -> "${m.groupValues[1]}を削除" },
        Regex("Reorder (.+)") to { m: MatchResult -> "${m.groupValues[1]}の順序を変更" },
        Regex("Delete (.+)") to { m: MatchResult -> "${m.groupValues[1]}を削除" },
        Regex("Choose (.+)") to { m: MatchResult -> "${m.groupValues[1]}を選択" },
        Regex("Configure (.+)") to { m: MatchResult -> "${m.groupValues[1]}を設定" }
    )
    fun text(english: String): String {
        messages[english]?.let { return it }
        for ((pattern, translate) in patterns) pattern.matchEntire(english)?.let { return translate(it) }
        return english // User content and product/model names are deliberately not translated.
    }
    internal fun contains(english: String): Boolean = english in messages
}
