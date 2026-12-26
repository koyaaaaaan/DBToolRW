import {
  AppConfig,
  BatchExecutionResult,
  CellValue,
  ColumnDef,
  ConnectionProfile,
  DbKind,
  QueryResult,
  RowChangeSet,
  StartupCsvConfigs,
  TableInfo,
  TableLayout,
} from '../types/db';

export interface ConnectResponse {
  sessionId: string;
  dbKind: DbKind;
  envName: string;
  schemas: string[];
  currentSchema: string;
  serverVersion?: string | null;
}

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

async function tauriInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

// ---------- In-memory Demo DB (for Vite browser preview only) ----------
const demoOrders: CellValue[][] = Array.from({ length: 1250 }, (_, idx) => {
  const i = idx + 1;
  const uid = (i % 50) + 1;
  const pid = (i % 20) + 1;
  const qty = (i % 5) + 1;
  const statuses = ['pending', 'paid', 'shipped', 'delivered', 'cancelled'];
  return [
    i,
    uid,
    pid,
    qty,
    qty * pid * 1500,
    statuses[i % statuses.length],
    `2026-${String((i % 12) + 1).padStart(2, '0')}-${String((i % 28) + 1).padStart(2, '0')} 12:00:00`,
  ];
});

const demoUsers: CellValue[][] = Array.from({ length: 50 }, (_, idx) => {
  const i = idx + 1;
  const role = i <= 3 ? 'admin' : i <= 12 ? 'manager' : 'user';
  return [
    i,
    `user${String(i).padStart(3, '0')}@example.com`,
    `User ${String(i).padStart(3, '0')}`,
    role,
    {
      __type: 'nested',
      json: {
        tier: i % 5 === 0 ? 'enterprise' : 'standard',
        prefs: { theme: i % 2 === 0 ? 'dark' : 'light', locale: 'ja' },
        tags: ['active', role],
      },
    },
    i % 11 === 0 ? 0 : 1,
  ];
});

const DEMO_TABLES: Record<
  string,
  { comment: string; columns: ColumnDef[]; rows: CellValue[][]; createSql: string }
> = {
  users: {
    comment: 'ユーザーマスタ',
    columns: [
      { name: 'id', dataType: 'INTEGER', nullable: false, isPrimaryKey: true, comment: 'ユーザーID' },
      { name: 'email', dataType: 'TEXT', nullable: false, isPrimaryKey: false, comment: 'メールアドレス' },
      { name: 'name', dataType: 'TEXT', nullable: false, isPrimaryKey: false, comment: '氏名' },
      { name: 'role', dataType: 'TEXT', nullable: false, isPrimaryKey: false, comment: '権限' },
      { name: 'profile_json', dataType: 'JSON', nullable: true, isPrimaryKey: false, comment: '設定JSON' },
      { name: 'is_active', dataType: 'INTEGER', nullable: false, isPrimaryKey: false, comment: '有効フラグ' },
    ],
    rows: demoUsers,
    createSql: `CREATE TABLE users (\n  id INTEGER PRIMARY KEY,\n  email TEXT NOT NULL UNIQUE,\n  name TEXT NOT NULL,\n  role TEXT NOT NULL,\n  profile_json JSON,\n  is_active INTEGER DEFAULT 1\n);`,
  },
  orders: {
    comment: '注文トラン (1250件)',
    columns: [
      { name: 'id', dataType: 'INTEGER', nullable: false, isPrimaryKey: true, comment: '注文ID' },
      { name: 'user_id', dataType: 'INTEGER', nullable: false, isPrimaryKey: false, comment: 'ユーザーID' },
      { name: 'product_id', dataType: 'INTEGER', nullable: false, isPrimaryKey: false, comment: '商品ID' },
      { name: 'quantity', dataType: 'INTEGER', nullable: false, isPrimaryKey: false, comment: '数量' },
      { name: 'total_amount', dataType: 'INTEGER', nullable: false, isPrimaryKey: false, comment: '合計金額' },
      { name: 'status', dataType: 'TEXT', nullable: false, isPrimaryKey: false, comment: 'ステータス' },
      { name: 'ordered_at', dataType: 'TEXT', nullable: false, isPrimaryKey: false, comment: '注文日時' },
    ],
    rows: demoOrders,
    createSql: `CREATE TABLE orders (\n  id INTEGER PRIMARY KEY,\n  user_id INTEGER NOT NULL,\n  product_id INTEGER NOT NULL,\n  quantity INTEGER NOT NULL,\n  total_amount INTEGER NOT NULL,\n  status TEXT NOT NULL,\n  ordered_at TEXT NOT NULL\n);`,
  },
  attachments: {
    comment: '添付ファイル (BLOB)',
    columns: [
      { name: 'id', dataType: 'INTEGER', nullable: false, isPrimaryKey: true, comment: 'ID' },
      { name: 'filename', dataType: 'TEXT', nullable: false, isPrimaryKey: false, comment: 'ファイル名' },
      { name: 'mime_type', dataType: 'TEXT', nullable: false, isPrimaryKey: false, comment: 'MIME型' },
      { name: 'payload', dataType: 'BLOB', nullable: false, isPrimaryKey: false, comment: 'バイナリ', isBinary: true },
    ],
    rows: [
      [
        1,
        'sample.bin',
        'application/octet-stream',
        { __type: 'binary', size: 28, preview: '44 42 54 6F 6F 6C 52 57', base64: btoa('DBToolRW Binary Test Payload') },
      ],
    ],
    createSql: `CREATE TABLE attachments (\n  id INTEGER PRIMARY KEY,\n  filename TEXT NOT NULL,\n  mime_type TEXT NOT NULL,\n  payload BLOB NOT NULL\n);`,
  },
  legacy_temp_logs: {
    comment: '旧ログテーブル (廃止予定)',
    columns: [
      { name: 'id', dataType: 'INTEGER', nullable: false, isPrimaryKey: true, comment: 'ID' },
      { name: 'message', dataType: 'TEXT', nullable: true, isPrimaryKey: false, comment: 'メッセージ' },
    ],
    rows: [[1, 'deprecated log record']],
    createSql: `CREATE TABLE legacy_temp_logs (id INTEGER PRIMARY KEY, message TEXT);`,
  },
};

export async function loadAppConfig(): Promise<AppConfig> {
  if (isTauri()) {
    try {
      return await tauriInvoke<AppConfig>('load_app_config');
    } catch {
      // fallback to bundled config.json
    }
  }
  const resp = await fetch('/config.json');
  return resp.json();
}

export async function loadStartupCsvConfigs(): Promise<StartupCsvConfigs> {
  if (isTauri()) {
    return tauriInvoke<StartupCsvConfigs>('load_startup_csv_configs');
  }
  return {};
}

export async function fetchUrlText(url: string): Promise<string> {
  if (isTauri()) {
    return tauriInvoke<string>('fetch_url_text', { url });
  }
  const resp = await fetch(url);
  if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
  return resp.text();
}

export async function createSqliteDb(path: string): Promise<string> {
  if (isTauri()) {
    return tauriInvoke<string>('create_sqlite_db', { path });
  }
  return path;
}

export async function createSampleSqliteDb(path: string): Promise<string> {
  if (isTauri()) {
    return tauriInvoke<string>('create_sample_sqlite_db', { path });
  }
  return path;
}

export async function connectDb(profile: ConnectionProfile): Promise<ConnectResponse> {
  if (isTauri()) {
    return tauriInvoke<ConnectResponse>('connect_db', { profile });
  }
  return {
    sessionId: 'demo-session',
    dbKind: profile.dbKind,
    envName: profile.envName || 'DEMO',
    schemas: [profile.schema || 'main', 'archive'],
    currentSchema: profile.schema || 'main',
    serverVersion: 'Browser Preview Demo Store',
  };
}

export async function disconnectDb(sessionId: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke('disconnect_db', { sessionId });
  }
}

export async function listTables(sessionId: string, schema: string): Promise<TableInfo[]> {
  if (isTauri()) {
    return tauriInvoke<TableInfo[]>('list_tables', { sessionId, schema });
  }
  return Object.entries(DEMO_TABLES).map(([name, info]) => ({
    name,
    schema,
    comment: info.comment,
    rowCountEstimate: info.rows.length,
    tableType: 'TABLE',
  }));
}

export async function getTableLayout(
  sessionId: string,
  schema: string,
  table: string
): Promise<TableLayout> {
  if (isTauri()) {
    return tauriInvoke<TableLayout>('get_table_layout', { sessionId, schema, table });
  }
  const info = DEMO_TABLES[table] ?? DEMO_TABLES.users;
  return {
    schema,
    tableName: table,
    columns: info.columns,
    indexes: [
      { name: `pk_${table}`, columns: ['id'], unique: true, indexType: 'PRIMARY' },
      ...(table === 'orders'
        ? [{ name: 'idx_orders_status', columns: ['status'], unique: false, indexType: 'BTREE' }]
        : []),
    ],
    createSql: info.createSql,
  };
}

export async function executeQuery(
  sessionId: string,
  sql: string,
  schema: string,
  autoLimit: number | null,
  forExport = false
): Promise<QueryResult> {
  if (isTauri()) {
    return tauriInvoke<QueryResult>('execute_query', {
      sessionId,
      sql,
      schema,
      autoLimit,
      forExport,
    });
  }
  const t0 = performance.now();
  const upper = sql.trim().toUpperCase();
  if (!upper.startsWith('SELECT') && !upper.startsWith('WITH') && !upper.startsWith('SHOW')) {
    return {
      queryType: 'dml',
      columns: [],
      rows: [],
      totalFetched: 0,
      hasMore: false,
      truncatedAt1000: false,
      affectedRows: 3,
      executionMs: Math.round(performance.now() - t0) + 4,
      transactionId: `demo-tx-${Date.now()}`,
      message: '3 row(s) affected (demo)',
    };
  }
  const m = sql.match(/FROM\s+[`"'[]?(\w+)[`"'\]]?/i);
  const tbl = m?.[1]?.toLowerCase() ?? 'users';
  const info = DEMO_TABLES[tbl] ?? DEMO_TABLES.users;
  const limMatch = sql.match(/LIMIT\s+(\d+)/i);
  const requestedLimit = forExport ? info.rows.length : limMatch ? parseInt(limMatch[1], 10) : autoLimit ?? 100;
  const fetched = info.rows.slice(0, requestedLimit);
  const truncated = !forExport && fetched.length > 1000;
  return {
    queryType: 'select',
    columns: info.columns,
    rows: truncated ? fetched.slice(0, 1000) : fetched,
    totalFetched: fetched.length,
    hasMore: truncated,
    truncatedAt1000: truncated,
    affectedRows: 0,
    executionMs: Math.round(performance.now() - t0) + 6,
    sourceTable: tbl,
    sourceSchema: schema,
  };
}

export async function executeBatch(
  sessionId: string,
  sql: string,
  schema: string
): Promise<BatchExecutionResult> {
  if (isTauri()) {
    return tauriInvoke<BatchExecutionResult>('execute_batch', { sessionId, sql, schema });
  }
  const parts = sql
    .split(';')
    .map((s) => s.trim())
    .filter(Boolean);
  const results = parts.map((s, idx) => {
    const isSel = /^\s*(SELECT|WITH|SHOW)/i.test(s);
    return {
      index: idx + 1,
      sql: s,
      status: isSel ? ('skipped_select' as const) : ('executed' as const),
      affectedRows: isSel ? 0 : 1,
      message: isSel ? 'SELECT ignored' : '1 row(s) affected (demo)',
      executionMs: 3,
    };
  });
  return {
    transactionId: `demo-batch-${Date.now()}`,
    results,
    totalAffected: results.reduce((a, b) => a + b.affectedRows, 0),
    hasErrors: false,
  };
}

export async function commitTransaction(sessionId: string, txId: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke('commit_transaction', { sessionId, txId });
  }
}

export async function rollbackTransaction(sessionId: string, txId: string): Promise<void> {
  if (isTauri()) {
    await tauriInvoke('rollback_transaction', { sessionId, txId });
  }
}

export async function applyRowChanges(sessionId: string, changes: RowChangeSet): Promise<number> {
  if (isTauri()) {
    return tauriInvoke<number>('apply_row_changes', { sessionId, changes });
  }
  return changes.inserts.length + changes.updates.length + changes.deletes.length;
}

export async function explainQuery(sessionId: string, sql: string, schema: string): Promise<string> {
  if (isTauri()) {
    return tauriInvoke<string>('explain_query', { sessionId, sql, schema });
  }
  return `[id=0 parent=0] SCAN TABLE (demo explain plan)\nSQL: ${sql}`;
}

export async function saveBinaryFile(defaultName: string, base64Data: string): Promise<string | null> {
  if (isTauri()) {
    const { save } = await import('@tauri-apps/plugin-dialog');
    const path = await save({ defaultPath: defaultName });
    if (!path) return null;
    await tauriInvoke('save_binary_file', { path, base64Data });
    return path;
  }
  const bytes = Uint8Array.from(atob(base64Data), (c) => c.charCodeAt(0));
  const blob = new Blob([new Uint8Array(bytes)]);
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = defaultName;
  a.click();
  URL.revokeObjectURL(a.href);
  return defaultName;
}

export async function saveBytesFile(defaultName: string, bytes: Uint8Array): Promise<string | null> {
  if (isTauri()) {
    const { save } = await import('@tauri-apps/plugin-dialog');
    const path = await save({ defaultPath: defaultName });
    if (!path) return null;
    await tauriInvoke('write_bytes_file', { path, bytes: Array.from(bytes) });
    return path;
  }
  const blob = new Blob([new Uint8Array(bytes)]);
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = defaultName;
  a.click();
  URL.revokeObjectURL(a.href);
  return defaultName;
}

export async function pickSaveSqlitePath(defaultName: string): Promise<string | null> {
  if (isTauri()) {
    const { save } = await import('@tauri-apps/plugin-dialog');
    return save({
      defaultPath: defaultName,
      filters: [{ name: 'SQLite DB', extensions: ['db', 'sqlite', 'sqlite3'] }],
    });
  }
  return defaultName;
}

export async function pickOpenSqlitePath(): Promise<string | null> {
  if (isTauri()) {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const p = await open({
      multiple: false,
      filters: [{ name: 'SQLite / DuckDB', extensions: ['db', 'sqlite', 'sqlite3', 'duckdb'] }],
    });
    return typeof p === 'string' ? p : null;
  }
  return null;
}

export async function pickImportFolderFiles(): Promise<Array<{ tableName: string; name: string; buffer: ArrayBuffer }>> {
  if (isTauri()) {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const dir = await open({ directory: true, multiple: false });
    if (!dir || typeof dir !== 'string') return [];
    const paths = await tauriInvoke<string[]>('list_folder_data_files', { folder: dir });
    const out: Array<{ tableName: string; name: string; buffer: ArrayBuffer }> = [];
    for (const p of paths) {
      const bytes = await tauriInvoke<number[]>('read_bytes_file', { path: p });
      const name = p.split(/[\\/]/).pop() ?? p;
      const tableName = name.replace(/\.(csv|xlsx)$/i, '');
      out.push({ tableName, name, buffer: new Uint8Array(bytes).buffer });
    }
    return out;
  }
  return [];
}
