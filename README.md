# DBToolRW

Tauri v2 + React + TypeScript + Rust によるマルチDB対応デスクトップクライアントです。

## 主な機能

- **対応DB (11種 + 拡張可能な共通アダプタ設計)**
  - 標準ビルドで実動作:
    - **SQLite** (`rusqlite` bundled — DBファイル選択 / 新規作成 / 1,250件サンプルDB生成)
    - **MySQL / MariaDB** (`sqlx` pure Rust + rustls)
    - **PostgreSQL** (`sqlx` pure Rust + rustls)
    - **Microsoft SQL Server** (`tiberius` pure Rust TDS)
    - **Redis** (`redis` pure Rust)
    - **Elasticsearch** (`reqwest` HTTP REST)
    - **DynamoDB** (`reqwest` + AWS SigV4)
  - Cargo feature で有効化可能な拡張アダプタ:
    - **DuckDB** (`--features duckdb-native`)
    - **MongoDB** (`--features mongodb-native`)
    - **Cassandra** (`--features cassandra-native`)

- **多言語対応 (10言語)**
  - `en`, `ja`, `zh`, `es`, `fr`, `de`, `vi`, `my`, `tl`, `ms`
  - 配布者は `config.json`（実行ファイル同一フォルダ or アプリ設定フォルダ or `public/config.json`）でデフォルト言語や起動時ファイル同期などを指定できます。詳細は下記の「設定ファイル (`config.json`) とメタファイル仕様」を参照してください。

- **接続先設定 (2パターン)**
  1. 直接指定（DB種別 / ホスト / ポート / スキーマ / アカウント / 環境名）
  2. 接続先ファイル（JSON/CSV のローカル読込 または URL ダウンロード）＋ 環境選択 ＋ アカウントのみ入力
  - 一度ログインした接続設定は記憶され、削除も可能です。

- **SQL実行画面 & データグリッド**
  - 自動 `LIMIT 100`（SELECT以外では影響件数表示後に Commit / Rollback を選択）
  - `;` 区切り連続SQL実行（SELECT無視、結果ダイアログで Commit / Rollback）
  - 1,000件超過時は表示を制限しステータスバーへ警告（CSV/Excel Export では全件出力可能）
  - Monaco Editor によるテーブル名/カラム名/SQL構文補完、SQL整形、Explain
  - カラムヘッダーにコメント・PK表示、Binaryは `*binary*`（右クリックでダウンロード）、JSON等の階層データはクリックで閲覧/編集ダイアログ
  - **セル範囲選択は `Shift + 十字キー` のみ**
  - ショートカット / 右クリックメニュー:
    - `Ctrl + Shift + C`: 選択行データコピー
    - `Ctrl + Shift + V`: 行データペースト
    - `Ctrl + C`: 選択セルコピー
    - `Ctrl + E`: SQL入力欄へ WHERE 句追加（複数選択時は `IN (...)`）
    - 行追加 / 行削除 / 選択行の下に選択行数分の新規行追加 / 選択行削除
  - Primary Key ベースの差分コミット

- **CSV / Excel 入出力 & 管理者用画面**
  - CSV (UTF-8 BOM) / Excel (`.xlsx`) Export & 連続 Export（複数シート）
  - 単一テーブル Import & フォルダ指定の連続 Import (`テーブル名.csv` / `.xlsx`)
  - 接続先設定ファイル・テーブル追加Meta・カラム追加Meta のテンプレート出力 / 現在の設定出力 / CSV取込

## 設定ファイル (`config.json`) とメタファイル仕様

### `config.json`

配置場所の優先順位は以下のとおりです。

1. 実行ファイル（`.exe`）と同じ階層の `config.json`
2. アプリ設定ディレクトリの `config.json`
3. （ブラウザプレビュー時のみ）`public/config.json`

```json
{
  "defaultLanguage": "ja",
  "appTitle": "DBToolRW",
  "defaultRowLimit": 100,
  "maxDisplayRows": 1000,
  "allowConnectionFileDownload": true,
  "theme": "dark",
  "metaDir": "meta",
  "startupCsvUrls": {
    "connections": "http://example.com/connections.csv",
    "metaBaseUrl": "http://example.com/meta"
  }
}
```

| 項目 | 型 | デフォルト | 説明 |
| --- | --- | --- | --- |
| `defaultLanguage` | string | `"ja"` | 起動時の表示言語（`en` / `ja` / `zh` / `es` / `fr` / `de` / `vi` / `my` / `tl` / `ms`） |
| `appTitle` | string | `"DBToolRW"` | アプリ画面上部に表示するタイトル |
| `defaultRowLimit` | number | `100` | SELECT 実行時に自動付与する LIMIT 件数 |
| `maxDisplayRows` | number | `1000` | グリッド画面に表示する最大件数（Export は全件出力） |
| `allowConnectionFileDownload` | boolean | `true` | ログイン画面での接続先ファイル URL ダウンロード UI の表示可否 |
| `theme` | string | `"dark"` | テーマ設定（`"dark"` / `"light"`） |
| `metaDir` | string | `"meta"` | メタ CSV の探索フォルダ。相対パスは `.exe` 階層基準、絶対パスはそのまま使用。未指定・空文字時は `.exe` 階層直下の `meta` |
| `startupCsvUrls.connections` | string | `""` | 起動時にダウンロードして `.exe` 階層に保存する `connections.csv` の URL（`http://` / `https://`） |
| `startupCsvUrls.metaBaseUrl` | string | `""` | 起動時にメタ CSV をダウンロードするベース URL（末尾 `/` 有無どちらでも可） |

未指定の項目はデフォルト値が使われるため、既存の `config.json` に `metaDir` や `startupCsvUrls` が無くても動作します。

### 起動時ダウンロードの挙動

- `startupCsvUrls.connections` が指定されている場合、最初に `connections.csv` をダウンロードして `.exe` と同じ階層に保存します。
- `startupCsvUrls.metaBaseUrl` が指定されている場合、`all` および `connections.csv` に含まれる各 `envName` に対して以下を並列取得し、`metaDir` に保存します（ディレクトリが無い場合は自動作成）。
  - `{metaBaseUrl}/table_{環境名}.csv`
  - `{metaBaseUrl}/column_{環境名}.csv`
- 存在しない環境別メタファイル（HTTP `404`）は任意ファイルとしてエラーにせずスキップします。
- 変更検知は `ETag` / `Last-Modified`（アプリ設定ディレクトリ内の `startup_csv_cache.json` に記録）と既存ローカルファイルとのバイト比較で行い、**変更がない場合はローカルファイルを上書きしません**。
- タイムアウト（10秒）や通信エラー時は既存ローカルファイルを残したまま起動し、コンソールへ警告を出力します。`.exe` 階層や `metaDir` が書き込み不可の場合は、取得できた内容をメモリ上で反映します。

### 起動時の自動読込ファイル構成

文字コードはすべて **UTF-8（BOMあり／なし両対応）** です。

```text
DBToolRW.exe
config.json                 # 任意
connections.csv             # 任意（存在すればログイン画面を接続先ファイルモードで初期化）
meta/                       # metaDir（デフォルト）。サブフォルダ以下も再帰探索
  table_all.csv             # 全環境共通のテーブル追加メタ
  column_all.csv            # 全環境共通のカラム追加メタ
  table_DEV.csv             # DEV 環境用テーブル追加メタ
  column_DEV.csv            # DEV 環境用カラム追加メタ
  prod/
    table_PROD.csv          # サブフォルダ配置も可
    column_PROD.csv
```

- メタファイル名は `table_{環境名}.csv` / `column_{環境名}.csv`（接頭辞・拡張子は大文字小文字非依存）のみ読み込みます。
- `{環境名}` に `all`（大文字小文字問わず）を指定すると、全環境に適用される `ALL` として扱われます。
- **ファイル名の `{環境名}` が優先**されるため、CSV 内の `envName` 列は省略できます（管理画面からの手動 CSV インポート時は従来どおり CSV 内の `envName` 列を使用）。
- 接続時の `envName` との照合は大文字小文字を区別しません（例: `table_dev.csv` と `DEV` は一致）。
- 旧形式のファイル名 `table_meta.csv` / `column_meta.csv` は誤認防止のため自動読込の対象外です。
- 読み込み順は `ALL` が先頭、その後は環境名・ファイル名順です。

### `connections.csv` の仕様

ヘッダー行（大文字小文字非依存）:

```csv
envName,dbKind,host,port,schema,filePath,extraJson
DEV,mysql,dev-db.internal,3306,app_dev,,
PROD,postgresql,prod-db.internal,5432,public,,"{""database"":""app_prod""}"
LOCAL_SQLITE,sqlite,localhost,0,main,C:/data/sample.db,
```

| 列名 | 必須 | 説明 |
| --- | --- | --- |
| `envName` | ○ | 環境名（`metaBaseUrl` のダウンロード対象やメタ照合キーにも使用） |
| `dbKind` | ○ | `mysql` / `mariadb` / `sqlite` / `postgresql` / `mssql` / `duckdb` / `mongodb` / `cassandra` / `redis` / `elasticsearch` / `dynamodb` |
| `host` | ○ | ホスト名（SQLite 等では `localhost` 等で可） |
| `port` | ○ | ポート番号 |
| `schema` |  | スキーマ名 |
| `filePath` |  | SQLite / DuckDB の DB ファイルパス |
| `extraJson` |  | 追加パラメータの JSON 文字列（例: `{"database":"app_prod"}`） |

※ 認証情報（ユーザー名・パスワード）は含めず、ログイン時に入力します。JSON 形式の配列・オブジェクトも解析可能です。

### `table_{環境名}.csv` の仕様

ヘッダー行（`envName` は省略可）:

```csv
schema,tableName,flag,note
main,legacy_temp_logs,deprecated,Replaced by audit_logs_v2
main,orders,high_load,Large table - use WHERE clause
main,users,readonly,Editing restricted in PROD
```

| 列名 | 必須 | 説明 |
| --- | --- | --- |
| `envName` |  | ファイル名の `{環境名}` が優先されるため省略可 |
| `schema` |  | スキーマ名（空欄時は全スキーマ一致） |
| `tableName` | ○ | テーブル名 |
| `flag` |  | 下記のいずれか（未指定・不正値は `editable`） |
| `note` |  | 備考メモ |

- `flag` の値:
  - `editable`: 編集可
  - `readonly`: 読み取り専用（グリッド編集・インポート不可）
  - `deprecated`: 廃止予定（テーブル一覧で取り消し線表示）
  - `high_load`: 高負荷テーブル（一覧アイコンおよび選択時の警告通知）

### `column_{環境名}.csv` の仕様

ヘッダー行（`envName` は省略可）:

```csv
schema,tableName,columnName,kind,value
main,orders,user_id,relation,users.id
main,orders,status,enum_source,OrderStatusEnum (pending/paid/shipped/delivered/cancelled)
main,users,is_active,config_value,1=Active, 0=Disabled
main,legacy_temp_logs,message,deprecated_unused,Unused since v2.0
```

| 列名 | 必須 | 説明 |
| --- | --- | --- |
| `envName` |  | ファイル名の `{環境名}` が優先されるため省略可 |
| `schema` |  | スキーマ名（空欄時は全スキーマ一致） |
| `tableName` | ○ | テーブル名 |
| `columnName` | ○ | カラム名 |
| `kind` |  | 下記のいずれか（未指定・不正値は `relation`） |
| `value` |  | 補足内容（テーブルレイアウトダイアログに表示） |

- `kind` の値:
  - `relation`: リレーション先
  - `config_value`: 設定値・コード値の意味
  - `enum_source`: Enum / 定数定義元
  - `deprecated_unused`: 廃止・未使用

## 開発・ビルド

```powershell
# 依存インストール
npm install

# ブラウザプレビュー (デモDBでUI動作確認)
npm run dev

# Tauri デスクトップ開発起動
npm run tauri dev

# ネイティブデスクトップビルド
npm run tauri build
```
