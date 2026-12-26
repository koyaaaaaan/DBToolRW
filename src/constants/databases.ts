import { DbKind } from '../types/db';

export interface DbSpec {
  kind: DbKind;
  label: string;
  defaultPort: number;
  category: 'rdbms' | 'document' | 'widecolumn' | 'keyvalue' | 'search';
  needsFile: boolean;
  needsSchema: boolean;
  supportsSql: boolean;
  supportsTransactions: boolean;
  defaultSchema: string;
  schemaLabelKey: string;
  queryPlaceholder: string;
  sampleSelect: (table: string, schema?: string) => string;
  driverBadge: string;
}

export const DB_SPECS: DbSpec[] = [
  {
    kind: 'mysql',
    label: 'MySQL',
    defaultPort: 3306,
    category: 'rdbms',
    needsFile: false,
    needsSchema: true,
    supportsSql: true,
    supportsTransactions: true,
    defaultSchema: 'mydb',
    schemaLabelKey: 'schema',
    queryPlaceholder: 'SELECT * FROM users LIMIT 100;',
    sampleSelect: (t, s) => (s ? `SELECT * FROM \`${s}\`.\`${t}\` LIMIT 100;` : `SELECT * FROM \`${t}\` LIMIT 100;`),
    driverBadge: 'sqlx',
  },
  {
    kind: 'mariadb',
    label: 'MariaDB',
    defaultPort: 3306,
    category: 'rdbms',
    needsFile: false,
    needsSchema: true,
    supportsSql: true,
    supportsTransactions: true,
    defaultSchema: 'mydb',
    schemaLabelKey: 'schema',
    queryPlaceholder: 'SELECT * FROM users LIMIT 100;',
    sampleSelect: (t, s) => (s ? `SELECT * FROM \`${s}\`.\`${t}\` LIMIT 100;` : `SELECT * FROM \`${t}\` LIMIT 100;`),
    driverBadge: 'sqlx',
  },
  {
    kind: 'sqlite',
    label: 'SQLite',
    defaultPort: 0,
    category: 'rdbms',
    needsFile: true,
    needsSchema: false,
    supportsSql: true,
    supportsTransactions: true,
    defaultSchema: 'main',
    schemaLabelKey: 'schema',
    queryPlaceholder: 'SELECT * FROM users LIMIT 100;',
    sampleSelect: (t) => `SELECT * FROM "${t}" LIMIT 100;`,
    driverBadge: 'rusqlite',
  },
  {
    kind: 'postgresql',
    label: 'PostgreSQL',
    defaultPort: 5432,
    category: 'rdbms',
    needsFile: false,
    needsSchema: true,
    supportsSql: true,
    supportsTransactions: true,
    defaultSchema: 'public',
    schemaLabelKey: 'schema',
    queryPlaceholder: 'SELECT * FROM public.users LIMIT 100;',
    sampleSelect: (t, s) => (s ? `SELECT * FROM "${s}"."${t}" LIMIT 100;` : `SELECT * FROM "${t}" LIMIT 100;`),
    driverBadge: 'sqlx',
  },
  {
    kind: 'mssql',
    label: 'Microsoft SQL Server',
    defaultPort: 1433,
    category: 'rdbms',
    needsFile: false,
    needsSchema: true,
    supportsSql: true,
    supportsTransactions: true,
    defaultSchema: 'dbo',
    schemaLabelKey: 'schema',
    queryPlaceholder: 'SELECT TOP 100 * FROM dbo.users;',
    sampleSelect: (t, s) => (s ? `SELECT TOP 100 * FROM [${s}].[${t}];` : `SELECT TOP 100 * FROM [${t}];`),
    driverBadge: 'tiberius',
  },
  {
    kind: 'duckdb',
    label: 'DuckDB',
    defaultPort: 0,
    category: 'rdbms',
    needsFile: true,
    needsSchema: false,
    supportsSql: true,
    supportsTransactions: true,
    defaultSchema: 'main',
    schemaLabelKey: 'schema',
    queryPlaceholder: 'SELECT * FROM analytics LIMIT 100;',
    sampleSelect: (t) => `SELECT * FROM "${t}" LIMIT 100;`,
    driverBadge: 'adapter',
  },
  {
    kind: 'mongodb',
    label: 'MongoDB',
    defaultPort: 27017,
    category: 'document',
    needsFile: false,
    needsSchema: true,
    supportsSql: false,
    supportsTransactions: true,
    defaultSchema: 'app',
    schemaLabelKey: 'database',
    queryPlaceholder: '{"collection": "users", "filter": {}, "limit": 100}',
    sampleSelect: (t) => JSON.stringify({ collection: t, filter: {}, limit: 100 }, null, 2),
    driverBadge: 'adapter',
  },
  {
    kind: 'cassandra',
    label: 'Cassandra',
    defaultPort: 9042,
    category: 'widecolumn',
    needsFile: false,
    needsSchema: true,
    supportsSql: true,
    supportsTransactions: false,
    defaultSchema: 'my_keyspace',
    schemaLabelKey: 'keyspace',
    queryPlaceholder: 'SELECT * FROM users LIMIT 100;',
    sampleSelect: (t, s) => (s ? `SELECT * FROM "${s}"."${t}" LIMIT 100;` : `SELECT * FROM "${t}" LIMIT 100;`),
    driverBadge: 'adapter',
  },
  {
    kind: 'redis',
    label: 'Redis',
    defaultPort: 6379,
    category: 'keyvalue',
    needsFile: false,
    needsSchema: true,
    supportsSql: false,
    supportsTransactions: false,
    defaultSchema: '0',
    schemaLabelKey: 'dbIndex',
    queryPlaceholder: 'SCAN 0 MATCH * COUNT 100',
    sampleSelect: (t) => `GET ${t}`,
    driverBadge: 'redis',
  },
  {
    kind: 'elasticsearch',
    label: 'Elasticsearch',
    defaultPort: 9200,
    category: 'search',
    needsFile: false,
    needsSchema: false,
    supportsSql: false,
    supportsTransactions: false,
    defaultSchema: '',
    schemaLabelKey: 'index',
    queryPlaceholder: 'GET /my_index/_search\n{"query": {"match_all": {}}, "size": 100}',
    sampleSelect: (t) => `GET /${t}/_search\n${JSON.stringify({ query: { match_all: {} }, size: 100 }, null, 2)}`,
    driverBadge: 'reqwest',
  },
  {
    kind: 'dynamodb',
    label: 'DynamoDB',
    defaultPort: 8000,
    category: 'widecolumn',
    needsFile: false,
    needsSchema: true,
    supportsSql: false,
    supportsTransactions: false,
    defaultSchema: 'ap-northeast-1',
    schemaLabelKey: 'region',
    queryPlaceholder: '{"operation": "Scan", "TableName": "users", "Limit": 100}',
    sampleSelect: (t) => JSON.stringify({ operation: 'Scan', TableName: t, Limit: 100 }, null, 2),
    driverBadge: 'reqwest-sigv4',
  },
];

export const DB_SPEC_MAP: Record<DbKind, DbSpec> = DB_SPECS.reduce(
  (acc, spec) => {
    acc[spec.kind] = spec;
    return acc;
  },
  {} as Record<DbKind, DbSpec>
);
