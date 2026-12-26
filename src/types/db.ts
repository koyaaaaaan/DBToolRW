export type DbKind =
  | 'mysql'
  | 'mariadb'
  | 'sqlite'
  | 'postgresql'
  | 'mssql'
  | 'duckdb'
  | 'mongodb'
  | 'cassandra'
  | 'redis'
  | 'elasticsearch'
  | 'dynamodb';

export type LanguageCode =
  | 'en'
  | 'ja'
  | 'zh'
  | 'es'
  | 'fr'
  | 'de'
  | 'vi'
  | 'my'
  | 'tl'
  | 'ms';

export interface StartupCsvUrls {
  connections?: string | null;
  metaBaseUrl?: string | null;
}

export interface AppConfig {
  defaultLanguage: LanguageCode;
  appTitle: string;
  defaultRowLimit: number;
  maxDisplayRows: number;
  allowConnectionFileDownload: boolean;
  theme: 'dark' | 'light';
  metaDir?: string | null;
  startupCsvUrls?: StartupCsvUrls;
}

export interface EnvCsvFile {
  envName: string;
  fileName: string;
  content: string;
}

export interface StartupCsvConfigs {
  connectionsCsv?: string | null;
  tableMetaFiles?: EnvCsvFile[];
  columnMetaFiles?: EnvCsvFile[];
  updatedFiles?: string[];
  skippedFiles?: string[];
  errors?: string[];
}

export interface ConnectionProfile {
  id: string;
  envName: string;
  dbKind: DbKind;
  host: string;
  port: number;
  schema: string;
  username: string;
  password?: string;
  filePath?: string; // For SQLite / DuckDB
  extra?: Record<string, string>; // TLS, region, keyspace, authSource, etc.
  source: 'manual' | 'file';
  lastUsedAt?: string;
}

export interface ConnectionFileEntry {
  envName: string;
  dbKind: DbKind;
  host: string;
  port: number;
  schema: string;
  filePath?: string;
  extra?: Record<string, string>;
}

export type TableAccessFlag = 'editable' | 'readonly' | 'deprecated' | 'high_load';

export interface TableMetaEntry {
  envName: string; // 'ALL' or specific env name
  schema: string;
  tableName: string;
  flag: TableAccessFlag;
  note: string;
}

export type ColumnMetaKind = 'relation' | 'config_value' | 'enum_source' | 'deprecated_unused';

export interface ColumnMetaEntry {
  envName: string; // 'ALL' or specific env name
  schema: string;
  tableName: string;
  columnName: string;
  kind: ColumnMetaKind;
  value: string;
}

export interface TableInfo {
  name: string;
  schema: string;
  comment?: string;
  rowCountEstimate?: number;
  tableType?: string; // TABLE, VIEW, COLLECTION, INDEX, KEYSPACE, etc.
}

export interface ColumnDef {
  name: string;
  dataType: string;
  nullable: boolean;
  isPrimaryKey: boolean;
  defaultValue?: string | null;
  comment?: string | null;
  isBinary?: boolean;
  extra?: string | null;
}

export interface IndexDef {
  name: string;
  columns: string[];
  unique: boolean;
  indexType?: string;
  definition?: string;
}

export interface TableLayout {
  schema: string;
  tableName: string;
  columns: ColumnDef[];
  indexes: IndexDef[];
  createSql: string;
}

export type CellValue =
  | null
  | string
  | number
  | boolean
  | { __type: 'binary'; size: number; preview: string; base64?: string }
  | { __type: 'nested'; json: unknown };

export interface QueryResult {
  queryType: 'select' | 'dml' | 'ddl' | 'other';
  columns: ColumnDef[];
  rows: CellValue[][];
  totalFetched: number;
  hasMore: boolean;
  truncatedAt1000: boolean;
  affectedRows: number;
  executionMs: number;
  transactionId?: string | null;
  message?: string;
  sourceTable?: string | null;
  sourceSchema?: string | null;
}

export interface BatchStatementResult {
  index: number;
  sql: string;
  status: 'executed' | 'skipped_select' | 'error';
  affectedRows: number;
  message: string;
  executionMs: number;
}

export interface BatchExecutionResult {
  transactionId?: string | null;
  results: BatchStatementResult[];
  totalAffected: number;
  hasErrors: boolean;
}

export interface RowChangeSet {
  schema: string;
  tableName: string;
  primaryKeys: string[];
  columns: string[];
  inserts: Record<string, unknown>[];
  updates: Array<{ pk: Record<string, unknown>; changes: Record<string, unknown> }>;
  deletes: Array<{ pk: Record<string, unknown> }>;
}

export interface SqlTab {
  id: string;
  title: string;
  sql: string;
  schema: string;
  sourceTable?: string; // Set when opened from table search
  sourceSchema?: string;
  tableColumns?: ColumnDef[]; // Used for editor autocomplete
  result: QueryResult | null;
  isLoading: boolean;
  error: string | null;
  pendingTxId: string | null;
  pendingTxMessage: string | null;
  // Dirty row tracking for editable grid
  dirtyInserts: Set<number>;
  dirtyUpdates: Map<number, Set<number>>; // rowIdx -> set of colIdx
  dirtyDeletes: Set<number>;
  originalRows: CellValue[][];
  explainResult: string | null;
}

export interface SavedMetaStore {
  tableMeta: TableMetaEntry[];
  columnMeta: ColumnMetaEntry[];
}
